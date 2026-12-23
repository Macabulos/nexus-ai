//! The NEXUS task engine.
//!
//! One call to [`TaskEngine::run_turn`] does the full loop:
//! understand -> plan -> check permissions -> execute with retries ->
//! recover (optional) -> verify -> report.
//!
//! The engine has no Windows or AI-provider dependencies: tools come from the
//! [`ToolRegistry`], AI comes from an [`AiProvider`], approvals come from an
//! [`ApprovalHandler`]. This keeps it fully testable with doubles.

use crate::approval::{ApprovalDecision, ApprovalKind, ApprovalHandler, ApprovalRequest};
use crate::error::{NexusError, Result};
use crate::events::{AgentEvent, EventBus};
use crate::plan::{
    clean_text_reply, offline_reply, parse_plan_json, plan_offline, truncate_chars, PlanSource, PlanStep, TaskPlan,
};
use crate::prompts;
use crate::report::build_report;
use crate::tool::{ConfirmRequest, ToolContext, ToolOutcome, ToolRegistry};
use crate::types::{AiProvider, ChatMessage, CompletionRequest};
use nexus_database::NewStep;
use nexus_memory::{ContextBundle, MemoryStore};
use nexus_security::{Gate, SecurityManager};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Running,
    Completed,
    Partial,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Running => "running",
            TaskStatus::Completed => "completed",
            TaskStatus::Partial => "partial",
            TaskStatus::Failed => "failed",
            TaskStatus::Cancelled => "cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Running,
    Completed,
    Failed,
    Denied,
    Cancelled,
    Skipped,
}

impl StepStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            StepStatus::Running => "running",
            StepStatus::Completed => "completed",
            StepStatus::Failed => "failed",
            StepStatus::Denied => "denied",
            StepStatus::Cancelled => "cancelled",
            StepStatus::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutedStep {
    pub index: usize,
    pub step: PlanStep,
    pub status: StepStatus,
    pub verified: Option<bool>,
    pub summary: String,
    pub error: Option<String>,
    pub attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnResult {
    pub turn_id: String,
    pub conversation_id: String,
    pub task_id: Option<String>,
    pub status: TaskStatus,
    pub reply: String,
    pub steps_ok: usize,
    pub steps_failed: usize,
    pub verified: Option<bool>,
}

/// Limits and timeouts for task execution.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Maximum steps in one plan.
    pub max_steps: usize,
    /// Maximum recovery plans after failed steps.
    pub max_replans: usize,
    /// Timeout for one tool call.
    pub step_timeout: Duration,
    /// Retries after a retryable failure (total attempts = retries + 1).
    pub max_retries: u32,
    /// Base delay between retries; grows with each attempt.
    pub retry_delay: Duration,
    /// Folder where screenshots are saved, when set.
    pub screenshot_dir: Option<PathBuf>,
    /// Messages of conversation context sent to the model.
    pub context_messages: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            max_steps: 24,
            max_replans: 2,
            step_timeout: Duration::from_secs(90),
            max_retries: 2,
            retry_delay: Duration::from_millis(600),
            screenshot_dir: None,
            context_messages: 10,
        }
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn lower_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_lowercase(), chars.as_str()),
        None => String::new(),
    }
}

fn preview_args(args_text: &str) -> String {
    truncate_chars(args_text, 260)
}

pub struct TaskEngine {
    registry: Arc<ToolRegistry>,
    security: Arc<SecurityManager>,
    memory: Arc<MemoryStore>,
    events: EventBus,
    approval: Arc<dyn ApprovalHandler>,
    config: EngineConfig,
    provider: RwLock<Option<Arc<dyn AiProvider>>>,
    cancel: Mutex<Option<CancellationToken>>,
    run_lock: AsyncMutex<()>,
}

impl TaskEngine {
    pub fn new(
        registry: Arc<ToolRegistry>,
        security: Arc<SecurityManager>,
        memory: Arc<MemoryStore>,
        events: EventBus,
        approval: Arc<dyn ApprovalHandler>,
        config: EngineConfig,
    ) -> Self {
        Self {
            registry,
            security,
            memory,
            events,
            approval,
            config,
            provider: RwLock::new(None),
            cancel: Mutex::new(None),
            run_lock: AsyncMutex::new(()),
        }
    }

    pub fn registry(&self) -> &Arc<ToolRegistry> {
        &self.registry
    }

    pub fn security(&self) -> &Arc<SecurityManager> {
        &self.security
    }

    pub fn memory(&self) -> &Arc<MemoryStore> {
        &self.memory
    }

    pub fn events(&self) -> &EventBus {
        &self.events
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// Install or remove the AI provider (None = offline mode).
    pub fn set_provider(&self, provider: Option<Arc<dyn AiProvider>>) {
        if let Ok(mut guard) = self.provider.write() {
            *guard = provider;
        }
    }

    pub fn provider(&self) -> Option<Arc<dyn AiProvider>> {
        self.provider.read().ok().and_then(|g| g.clone())
    }

    fn lock_cancel(&self) -> std::sync::MutexGuard<'_, Option<CancellationToken>> {
        match self.cancel.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Cancel the task that is running now. Returns false when nothing runs.
    pub fn cancel_current(&self) -> bool {
        let guard = self.lock_cancel();
        if let Some(token) = guard.as_ref() {
            if !token.is_cancelled() {
                token.cancel();
                return true;
            }
        }
        false
    }

    /// True while a turn is running.
    pub fn is_busy(&self) -> bool {
        self.lock_cancel()
            .as_ref()
            .map(|t| !t.is_cancelled())
            .unwrap_or(false)
    }

    // ------------------------------------------------------------------
    // Main entry point
    // ------------------------------------------------------------------

    /// Run one user turn: plan, execute, verify and report.
    pub async fn run_turn(&self, conversation_id: &str, instruction: &str, turn_id: Option<String>) -> TurnResult {
        let _run_guard = self.run_lock.lock().await;
        let turn_id = turn_id.unwrap_or_else(|| Uuid::new_v4().to_string());
        let instruction = instruction.trim().to_string();
        let cancel = CancellationToken::new();
        {
            *self.lock_cancel() = Some(cancel.clone());
        }
        self.events.emit(AgentEvent::TurnStarted {
            turn_id: turn_id.clone(),
            conversation_id: conversation_id.to_string(),
            instruction: instruction.clone(),
        });

        if instruction.is_empty() {
            return self
                .conclude_chat(
                    conversation_id,
                    &turn_id,
                    "Please type an instruction or press the microphone button.",
                    TaskStatus::Completed,
                )
                .await;
        }

        let _ = self.memory.ensure_conversation(conversation_id, &instruction);
        let _ = self.memory.append_message(conversation_id, "user", &instruction, None);

        if self.security.is_emergency_stopped() {
            let reply = "Emergency stop is active. Press Resume before you send a new request.".to_string();
            return self
                .conclude_chat(conversation_id, &turn_id, &reply, TaskStatus::Cancelled)
                .await;
        }

        self.events.emit(AgentEvent::Status {
            phase: "planning".to_string(),
            message: "Understanding your request…".to_string(),
        });

        let provider = self.provider();
        let context = self
            .memory
            .build_context(conversation_id, self.config.context_messages)
            .unwrap_or_default();

        // ---- 1. Plan -----------------------------------------------------
        let mut plan: TaskPlan = match &provider {
            Some(p) => match if !p.chat_only() {
                self.plan_with_model(p, &instruction, &context).await
            } else if let Some(plan) = plan_offline(&instruction) {
                Ok(plan)
            } else {
                self.chat_with_model(p, &instruction, &context).await
            } {
                Ok(plan) => plan,
                Err(err) => {
                    self.events.emit(AgentEvent::Info {
                        message: format!("AI planner could not be used: {}", err.message),
                    });
                    match plan_offline(&instruction) {
                        Some(mut offline) => {
                            offline.notes.push(format!(
                                "The AI planner failed ({}), so NEXUS used the built-in offline planner.",
                                err.message
                            ));
                            offline
                        }
                        None => {
                            let reply = format!(
                                "I could not reach the AI provider: {}\n\n{}",
                                err.message,
                                offline_reply(&instruction)
                            );
                            self.security.audit(
                                "agent",
                                "plan.failed",
                                Some("ai_provider"),
                                "error",
                                Some(&truncate_chars(&err.message, 200)),
                            );
                            return self
                                .conclude_chat(conversation_id, &turn_id, &reply, TaskStatus::Failed)
                                .await;
                        }
                    }
                }
            },
            None => match plan_offline(&instruction) {
                Some(plan) => plan,
                None => {
                    let reply = offline_reply(&instruction);
                    return self
                        .conclude_chat(conversation_id, &turn_id, &reply, TaskStatus::Completed)
                        .await;
                }
            },
        };

        // Conversation-only answer.
        if plan.steps.is_empty() {
            let reply = plan
                .reply
                .clone()
                .filter(|r| !r.trim().is_empty())
                .unwrap_or_else(|| offline_reply(&instruction));
            return self
                .conclude_chat(conversation_id, &turn_id, &reply, TaskStatus::Completed)
                .await;
        }

        // Enforce the plan limit.
        if plan.steps.len() > self.config.max_steps {
            plan.steps.truncate(self.config.max_steps);
            plan.notes.push(format!("The plan was limited to {} steps.", self.config.max_steps));
        }
        if plan.goal.trim().is_empty() {
            plan.goal = truncate_chars(&instruction, 90);
        }
        let notes: Vec<String> = plan.notes.clone();

        // Provider used during the task: an offline fallback plan must not
        // keep calling a provider that just failed.
        let task_provider: Option<Arc<dyn AiProvider>> = if plan.source == PlanSource::Offline {
            None
        } else {
            provider.clone()
        };

        // ---- 2. Record and announce the plan ------------------------------
        let task_id = Uuid::new_v4().to_string();
        let plan_json = serde_json::to_string(&plan).unwrap_or_else(|_| "{}".to_string());
        let _ = self.memory.db().insert_task_run(
            &task_id,
            Some(conversation_id),
            &truncate_chars(&plan.goal, 120),
            &instruction,
            TaskStatus::Running.as_str(),
            Some(&plan_json),
        );
        self.security
            .audit("agent", "task.started", Some(&task_id), "ok", Some(&truncate_chars(&instruction, 200)));
        self.events.emit(AgentEvent::PlanCreated {
            task_id: task_id.clone(),
            goal: plan.goal.clone(),
            steps: plan.steps.clone(),
            source: plan.source.as_str().to_string(),
            notes: notes.clone(),
            reply: plan.reply.clone(),
        });

        let ctx = ToolContext {
            security: self.security.clone(),
            memory: self.memory.clone(),
            events: self.events.clone(),
            cancel: cancel.clone(),
            task_id: task_id.clone(),
            conversation_id: conversation_id.to_string(),
        };

        // ---- 3. Execute ----------------------------------------------------
        let executed = self.execute_plan(&task_id, &plan, &task_provider, &ctx).await;

        // ---- 4. Report -----------------------------------------------------
        let cancelled = executed.iter().any(|s| s.status == StepStatus::Cancelled) || ctx.cancel.is_cancelled();
        let draft = build_report(&plan, &executed, &notes, cancelled);
        let steps_ok = executed.iter().filter(|s| s.status == StepStatus::Completed).count();
        let steps_failed = executed
            .iter()
            .filter(|s| matches!(s.status, StepStatus::Failed | StepStatus::Denied))
            .count();
        let all_verified = !executed.is_empty()
            && executed
                .iter()
                .all(|s| s.status == StepStatus::Completed && s.verified == Some(true));

        let status = if cancelled {
            TaskStatus::Cancelled
        } else if steps_failed == 0 && steps_ok > 0 {
            TaskStatus::Completed
        } else if steps_ok > 0 {
            TaskStatus::Partial
        } else {
            TaskStatus::Failed
        };

        let reply = match (&task_provider, status) {
            (Some(p), TaskStatus::Completed | TaskStatus::Partial) if !cancelled => {
                self.events.emit(AgentEvent::Status {
                    phase: "reporting".to_string(),
                    message: "Writing the result…".to_string(),
                });
                match self.summarize_with_model(p, &instruction, &executed, &draft, &notes).await {
                    Ok(text) if !text.trim().is_empty() => text,
                    Ok(_) => draft.clone(),
                    Err(err) => {
                        self.events.emit(AgentEvent::Info {
                            message: format!("The AI summary failed ({}); showing the built-in report.", err.message),
                        });
                        draft.clone()
                    }
                }
            }
            _ => draft.clone(),
        };

        let verified = if status == TaskStatus::Completed {
            Some(all_verified)
        } else {
            None
        };

        let metadata = serde_json::json!({
            "task_id": task_id,
            "status": status.as_str(),
            "verified": all_verified,
            "steps_ok": steps_ok,
            "steps_failed": steps_failed,
        })
        .to_string();
        let message_id = self
            .memory
            .append_message(conversation_id, "assistant", &reply, Some(&metadata))
            .unwrap_or(0);
        let error_text = executed.iter().find_map(|s| s.error.clone());
        let _ = self.memory.db().finish_task_run(
            &task_id,
            status.as_str(),
            Some(&truncate_chars(&reply, 1500)),
            error_text.as_deref(),
        );
        self.security.audit(
            "agent",
            "task.finished",
            Some(&task_id),
            status.as_str(),
            Some(&format!(
                "ok={steps_ok} failed={steps_failed} verified={all_verified}"
            )),
        );

        self.events.emit(AgentEvent::TaskFinished {
            task_id: task_id.clone(),
            conversation_id: conversation_id.to_string(),
            status: status.as_str().to_string(),
            summary: reply.clone(),
            verified: Some(all_verified),
            steps_ok,
            steps_failed,
        });
        self.events.emit(AgentEvent::AssistantMessage {
            turn_id: turn_id.clone(),
            conversation_id: conversation_id.to_string(),
            message_id,
            content: reply.clone(),
            task_id: Some(task_id.clone()),
            status: status.as_str().to_string(),
            verified: Some(all_verified),
        });
        self.events.emit(AgentEvent::Status {
            phase: "idle".to_string(),
            message: idle_message(status).to_string(),
        });
        *self.lock_cancel() = None;

        TurnResult {
            turn_id,
            conversation_id: conversation_id.to_string(),
            task_id: Some(task_id),
            status,
            reply,
            steps_ok,
            steps_failed,
            verified,
        }
    }

    async fn conclude_chat(
        &self,
        conversation_id: &str,
        turn_id: &str,
        content: &str,
        status: TaskStatus,
    ) -> TurnResult {
        let metadata = serde_json::json!({ "status": status.as_str() }).to_string();
        let message_id = self
            .memory
            .append_message(conversation_id, "assistant", content, Some(&metadata))
            .unwrap_or(0);
        self.events.emit(AgentEvent::AssistantMessage {
            turn_id: turn_id.to_string(),
            conversation_id: conversation_id.to_string(),
            message_id,
            content: content.to_string(),
            task_id: None,
            status: status.as_str().to_string(),
            verified: None,
        });
        self.events.emit(AgentEvent::Status {
            phase: "idle".to_string(),
            message: "Ready".to_string(),
        });
        *self.lock_cancel() = None;
        TurnResult {
            turn_id: turn_id.to_string(),
            conversation_id: conversation_id.to_string(),
            task_id: None,
            status,
            reply: content.to_string(),
            steps_ok: 0,
            steps_failed: 0,
            verified: None,
        }
    }

    // ------------------------------------------------------------------
    // Planning with the model
    // ------------------------------------------------------------------

    async fn plan_with_model(
        &self,
        provider: &Arc<dyn AiProvider>,
        instruction: &str,
        context: &ContextBundle,
    ) -> Result<TaskPlan> {
        let specs = self.registry.specs();
        let messages = vec![
            ChatMessage::system(prompts::planner_system_prompt(&specs)),
            ChatMessage::user(prompts::planner_user_prompt(instruction, context)),
        ];
        let response = provider
            .complete(CompletionRequest {
                messages,
                tools: Vec::new(),
                temperature: Some(0.1),
                max_tokens: Some(1600),
            })
            .await
            .map_err(|e| NexusError::ai(format!("AI planning request failed: {}", e.message)))?;
        let text = response.content.unwrap_or_default();
        parse_plan_json(&text, &self.registry, instruction).map_err(NexusError::ai)
    }

    /// Plain answer without tools, kept short so a small model on a slow PC can read it.
    async fn chat_with_model(
        &self,
        provider: &Arc<dyn AiProvider>,
        instruction: &str,
        context: &ContextBundle,
    ) -> Result<TaskPlan> {
        let response = provider
            .complete(CompletionRequest {
                messages: vec![
                    ChatMessage::system(prompts::CHAT_ONLY_SYSTEM_PROMPT),
                    ChatMessage::user(prompts::chat_user_prompt(instruction, context)),
                ],
                tools: Vec::new(),
                temperature: Some(0.3),
                max_tokens: Some(200),
            })
            .await?;
        let text = clean_text_reply(&response.content.unwrap_or_default());
        if text.is_empty() {
            return Err(NexusError::ai("The AI model returned an empty answer."));
        }
        Ok(TaskPlan {
            goal: truncate_chars(instruction, 90),
            steps: Vec::new(),
            source: PlanSource::Model,
            reply: Some(text),
            notes: Vec::new(),
        })
    }

    async fn replan_with_model(
        &self,
        provider: &Arc<dyn AiProvider>,
        instruction: &str,
        executed: &[ExecutedStep],
        remaining: &[PlanStep],
        failure: &str,
    ) -> Result<Vec<PlanStep>> {
        let specs = self.registry.specs();
        let messages = vec![
            ChatMessage::system(prompts::planner_system_prompt(&specs)),
            ChatMessage::user(prompts::recovery_user_prompt(instruction, executed, remaining, failure)),
        ];
        let response = provider
            .complete(CompletionRequest {
                messages,
                tools: Vec::new(),
                temperature: Some(0.2),
                max_tokens: Some(1200),
            })
            .await
            .map_err(|e| NexusError::ai(format!("Recovery planning request failed: {}", e.message)))?;
        let text = response.content.unwrap_or_default();
        let plan = parse_plan_json(&text, &self.registry, instruction).map_err(NexusError::ai)?;
        Ok(plan.steps)
    }

    async fn summarize_with_model(
        &self,
        provider: &Arc<dyn AiProvider>,
        instruction: &str,
        executed: &[ExecutedStep],
        draft: &str,
        notes: &[String],
    ) -> Result<String> {
        let response = provider
            .complete(CompletionRequest {
                messages: vec![
                    ChatMessage::system(
                        "You are NEXUS, a careful Windows computer assistant. You report only facts that NEXUS observed.",
                    ),
                    ChatMessage::user(prompts::summary_user_prompt(instruction, executed, draft, notes)),
                ],
                tools: Vec::new(),
                temperature: Some(0.2),
                max_tokens: Some(320),
            })
            .await?;
        let text = clean_text_reply(&response.content.unwrap_or_default());
        if text.is_empty() {
            return Err(NexusError::ai("The AI provider returned an empty final answer."));
        }
        Ok(text)
    }

    // ------------------------------------------------------------------
    // Execution
    // ------------------------------------------------------------------

    async fn execute_plan(
        &self,
        task_id: &str,
        plan: &TaskPlan,
        provider: &Option<Arc<dyn AiProvider>>,
        ctx: &ToolContext,
    ) -> Vec<ExecutedStep> {
        let mut queue: VecDeque<PlanStep> = plan.steps.iter().cloned().collect();
        let mut executed: Vec<ExecutedStep> = Vec::new();
        let mut replans = 0usize;
        let mut step_rows = 0i64;
        let hard_limit = self.config.max_steps + self.config.max_replans * 3;

        self.events.emit(AgentEvent::Status {
            phase: "executing".to_string(),
            message: format!("Running {} step(s)…", plan.steps.len()),
        });

        while let Some(step) = queue.pop_front() {
            if ctx.is_cancelled() {
                break;
            }
            let index = executed.len();
            if index >= hard_limit {
                self.events.emit(AgentEvent::Info {
                    message: "The execution limit was reached.".to_string(),
                });
                break;
            }

            self.events.emit(AgentEvent::StepUpdated {
                task_id: task_id.to_string(),
                index,
                step: step.clone(),
                status: StepStatus::Running.as_str().to_string(),
                summary: None,
                error: None,
                verified: None,
                attempts: 0,
            });

            let Some(tool) = self.registry.get(&step.tool) else {
                let err = format!("Unknown tool \"{}\".", step.tool);
                executed.push(ExecutedStep {
                    index,
                    step: step.clone(),
                    status: StepStatus::Failed,
                    verified: Some(false),
                    summary: err.clone(),
                    error: Some(err.clone()),
                    attempts: 0,
                });
                self.events.emit(AgentEvent::StepUpdated {
                    task_id: task_id.to_string(),
                    index,
                    step,
                    status: StepStatus::Failed.as_str().to_string(),
                    summary: Some(err.clone()),
                    error: Some(err),
                    verified: Some(false),
                    attempts: 0,
                });
                break;
            };

            let args_text = serde_json::to_string(&step.args).unwrap_or_else(|_| "{}".to_string());
            let db_step = self
                .memory
                .db()
                .insert_step(&NewStep {
                    task_id,
                    idx: step_rows,
                    tool: &step.tool,
                    description: &step.description,
                    args: Some(&truncate_chars(&args_text, 4000)),
                })
                .unwrap_or(0);
            step_rows += 1;

            // ---- permission gate -----------------------------------------
            let permission = tool.permission();
            let mut blocked: Option<(StepStatus, String)> = None;
            match self.security.check(permission) {
                Gate::Allowed => {}
                Gate::Blocked(reason) => blocked = Some((StepStatus::Denied, reason)),
                Gate::NeedsApproval => {
                    let request = ApprovalRequest {
                        id: Uuid::new_v4().to_string(),
                        kind: ApprovalKind::Permission,
                        permission: Some(permission),
                        title: format!("Allow NEXUS to {}?", lower_first(permission.title())),
                        detail: permission.description().to_string(),
                        tool: Some(step.tool.clone()),
                        args_preview: Some(preview_args(&args_text)),
                        can_remember: true,
                        created_at: now(),
                    };
                    let decision = self.approval.request(&request, &ctx.cancel).await;
                    self.security.audit(
                        "agent",
                        "permission.requested",
                        Some(permission.key()),
                        decision.as_str(),
                        Some(&step.tool),
                    );
                    match decision {
                        ApprovalDecision::AllowOnce => {}
                        ApprovalDecision::AllowAlways => self.security.grant_always(permission),
                        ApprovalDecision::Deny => {
                            blocked = Some((
                                StepStatus::Denied,
                                "You denied this permission, so the step did not run.".to_string(),
                            ));
                        }
                        ApprovalDecision::Timeout => {
                            blocked = Some((
                                StepStatus::Denied,
                                "The permission request timed out.".to_string(),
                            ));
                        }
                    }
                }
            }

            // ---- confirmation gate ---------------------------------------
            if blocked.is_none() {
                if let Some(ConfirmRequest { title, detail }) = tool.confirm(&step.args) {
                    let request = ApprovalRequest {
                        id: Uuid::new_v4().to_string(),
                        kind: ApprovalKind::Confirmation,
                        permission: None,
                        title,
                        detail,
                        tool: Some(step.tool.clone()),
                        args_preview: Some(preview_args(&args_text)),
                        can_remember: false,
                        created_at: now(),
                    };
                    let decision = self.approval.request(&request, &ctx.cancel).await;
                    self.security.audit(
                        "agent",
                        "confirmation.requested",
                        Some(&step.tool),
                        decision.as_str(),
                        None,
                    );
                    match decision {
                        ApprovalDecision::AllowOnce | ApprovalDecision::AllowAlways => {}
                        ApprovalDecision::Deny => {
                            blocked = Some((
                                StepStatus::Denied,
                                "You declined this action, so the step did not run.".to_string(),
                            ));
                        }
                        ApprovalDecision::Timeout => {
                            blocked = Some((
                                StepStatus::Denied,
                                "The confirmation request timed out.".to_string(),
                            ));
                        }
                    }
                }
            }

            if let Some((status, reason)) = blocked {
                let _ = self.memory.db().finish_step(db_step, status.as_str(), Some(false), None, Some(&reason), 0);
                self.security
                    .audit("agent", "tool.blocked", Some(&step.tool), status.as_str(), Some(&reason));
                executed.push(ExecutedStep {
                    index,
                    step: step.clone(),
                    status,
                    verified: Some(false),
                    summary: reason.clone(),
                    error: Some(reason.clone()),
                    attempts: 0,
                });
                self.events.emit(AgentEvent::StepUpdated {
                    task_id: task_id.to_string(),
                    index,
                    step,
                    status: status.as_str().to_string(),
                    summary: Some(reason.clone()),
                    error: Some(reason),
                    verified: Some(false),
                    attempts: 0,
                });
                break;
            }

            // ---- execute with retries ------------------------------------
            let max_attempts = self.config.max_retries + 1;
            let mut attempt: u32 = 0;
            let mut outcome: Option<ToolOutcome> = None;
            let mut cancelled = false;

            while attempt < max_attempts {
                attempt += 1;
                if ctx.is_cancelled() {
                    cancelled = true;
                    break;
                }
                let result = tokio::select! {
                    biased;
                    _ = ctx.cancel.cancelled() => {
                        cancelled = true;
                        break;
                    }
                    r = tokio::time::timeout(self.config.step_timeout, tool.execute(step.args.clone(), ctx)) => r,
                };
                match result {
                    Ok(out) if out.ok => {
                        outcome = Some(out);
                        break;
                    }
                    Ok(out) => {
                        let retryable = out.retryable;
                        let message = out.error.clone().unwrap_or_else(|| out.summary.clone());
                        outcome = Some(out);
                        if !retryable || attempt >= max_attempts {
                            break;
                        }
                        self.events.emit(AgentEvent::Info {
                            message: format!(
                                "Step {} failed ({}). Retrying (attempt {}/{})…",
                                index + 1,
                                truncate_chars(&message, 160),
                                attempt + 1,
                                max_attempts
                            ),
                        });
                        tokio::select! {
                            _ = ctx.cancel.cancelled() => { cancelled = true; break; }
                            _ = tokio::time::sleep(self.config.retry_delay * attempt) => {}
                        }
                    }
                    Err(_) => {
                        let message = format!(
                            "The step timed out after {} seconds.",
                            self.config.step_timeout.as_secs()
                        );
                        outcome = Some(ToolOutcome::failure(&message, true));
                        if attempt >= max_attempts {
                            break;
                        }
                        self.events.emit(AgentEvent::Info {
                            message: format!(
                                "Step {} timed out. Retrying (attempt {}/{})…",
                                index + 1,
                                attempt + 1,
                                max_attempts
                            ),
                        });
                        tokio::select! {
                            _ = ctx.cancel.cancelled() => { cancelled = true; break; }
                            _ = tokio::time::sleep(self.config.retry_delay * attempt) => {}
                        }
                    }
                }
            }

            if cancelled {
                let reason = "Stopped before the step finished.".to_string();
                let _ = self.memory.db().finish_step(
                    db_step,
                    StepStatus::Cancelled.as_str(),
                    None,
                    None,
                    Some(&reason),
                    attempt as i64,
                );
                self.security
                    .audit("agent", "tool.execute", Some(&step.tool), "cancelled", None);
                executed.push(ExecutedStep {
                    index,
                    step: step.clone(),
                    status: StepStatus::Cancelled,
                    verified: Some(false),
                    summary: reason.clone(),
                    error: Some(reason.clone()),
                    attempts: attempt,
                });
                self.events.emit(AgentEvent::StepUpdated {
                    task_id: task_id.to_string(),
                    index,
                    step,
                    status: StepStatus::Cancelled.as_str().to_string(),
                    summary: Some(reason.clone()),
                    error: Some(reason),
                    verified: Some(false),
                    attempts: attempt,
                });
                break;
            }

            let out = outcome.unwrap_or_else(|| ToolOutcome::failure("The step produced no result.", false));

            // Screenshot event + optional file.
            if let Some(image) = &out.image {
                let mut saved_path: Option<String> = None;
                if let Some(dir) = &self.config.screenshot_dir {
                    let _ = std::fs::create_dir_all(dir);
                    let short: String = task_id.chars().take(8).collect();
                    let file = dir.join(format!("{}-{}.png", short, index + 1));
                    if std::fs::write(&file, &image.png).is_ok() {
                        saved_path = Some(file.to_string_lossy().to_string());
                    }
                }
                self.events.emit(AgentEvent::Screenshot {
                    task_id: Some(task_id.to_string()),
                    source: step.tool.clone(),
                    data_url: image.data_url.clone(),
                    width: image.width,
                    height: image.height,
                    saved_path,
                });
            }

            let (status, verified, summary, error) = if out.ok {
                (
                    StepStatus::Completed,
                    Some(out.verified),
                    out.summary.clone(),
                    None,
                )
            } else {
                (
                    StepStatus::Failed,
                    Some(false),
                    out.summary.clone(),
                    Some(out.error.clone().unwrap_or_else(|| out.summary.clone())),
                )
            };
            let summary_db = truncate_chars(&summary, 2000);
            let _ = self.memory.db().finish_step(
                db_step,
                status.as_str(),
                verified,
                Some(&summary_db),
                error.as_deref(),
                attempt as i64,
            );
            self.security.audit(
                "agent",
                "tool.execute",
                Some(&step.tool),
                if out.ok { "ok" } else { "error" },
                Some(&truncate_chars(&out.summary, 300)),
            );
            executed.push(ExecutedStep {
                index,
                step: step.clone(),
                status,
                verified,
                summary: out.summary.clone(),
                error: error.clone(),
                attempts: attempt,
            });
            self.events.emit(AgentEvent::StepUpdated {
                task_id: task_id.to_string(),
                index,
                step: step.clone(),
                status: status.as_str().to_string(),
                summary: Some(out.summary.clone()),
                error: error.clone(),
                verified,
                attempts: attempt,
            });

            if !out.ok {
                // ---- recovery -------------------------------------------
                if let Some(p) = provider {
                    if replans < self.config.max_replans && !ctx.is_cancelled() {
                        self.events.emit(AgentEvent::Status {
                            phase: "recovering".to_string(),
                            message: "A step failed. Asking the AI engine for a recovery plan…".to_string(),
                        });
                        let remaining: Vec<PlanStep> = queue.iter().cloned().collect();
                        let failure = out.error.clone().unwrap_or_else(|| out.summary.clone());
                        match self.replan_with_model(p, &plan.goal, &executed, &remaining, &failure).await {
                            Ok(new_steps) if !new_steps.is_empty() => {
                                replans += 1;
                                let mut combined: Vec<PlanStep> = new_steps.clone();
                                combined.extend(queue.iter().cloned());
                                combined.truncate(self.config.max_steps);
                                queue = combined.into_iter().collect();
                                self.security.audit(
                                    "agent",
                                    "task.replan",
                                    Some(task_id),
                                    "ok",
                                    Some(&format!("recovery plan {replans}")),
                                );
                                self.events.emit(AgentEvent::PlanCreated {
                                    task_id: task_id.to_string(),
                                    goal: plan.goal.clone(),
                                    steps: queue.iter().cloned().collect(),
                                    source: PlanSource::Recovery.as_str().to_string(),
                                    notes: vec![format!("Recovery plan {replans} after a failed step.")],
                                    reply: None,
                                });
                                continue;
                            }
                            Ok(_) => {
                                self.events.emit(AgentEvent::Info {
                                    message: "The AI engine did not find a recovery plan.".to_string(),
                                });
                                break;
                            }
                            Err(e) => {
                                self.events.emit(AgentEvent::Info {
                                    message: format!("Recovery planning failed: {}", e.message),
                                });
                                break;
                            }
                        }
                    }
                }
                break;
            }
        }

        executed
    }
}

fn idle_message(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Running => "Working…",
        TaskStatus::Completed => "Ready",
        TaskStatus::Partial => "Task finished with problems",
        TaskStatus::Failed => "Task failed",
        TaskStatus::Cancelled => "Stopped",
    }
}
