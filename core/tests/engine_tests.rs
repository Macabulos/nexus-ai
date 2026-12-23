use async_trait::async_trait;
use nexus_core::{
    AgentEvent, AiProvider, ApprovalDecision, ApprovalHandler, ApprovalKind, AutoApprove,
    CompletionRequest, CompletionResponse, EngineConfig, EventBus, ScriptedApprover, ScreenImage, TaskEngine,
    TaskStatus, Tool, ToolContext, ToolImage, ToolOutcome, ToolRegistry, ToolSpec,
};
use nexus_database::Database;
use nexus_memory::MemoryStore;
use nexus_security::{PathRoots, Permission, PermissionMode, SecurityManager};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast::Receiver;
use tokio::time::timeout;

// ---------------------------------------------------------------------------
// Test doubles
// ---------------------------------------------------------------------------

struct MockTool {
    name: &'static str,
    permission: Permission,
    confirm: Option<(&'static str, &'static str)>,
    script: Mutex<VecDeque<ToolOutcome>>,
    default: ToolOutcome,
    calls: AtomicUsize,
    delay: Duration,
    image: Option<ToolImage>,
}

impl MockTool {
    fn ok(name: &'static str, permission: Permission) -> Self {
        Self {
            name,
            permission,
            confirm: None,
            script: Mutex::new(VecDeque::new()),
            default: ToolOutcome::verified(format!("{name} worked")).with_data(json!({"tool": name})),
            calls: AtomicUsize::new(0),
            delay: Duration::ZERO,
            image: None,
        }
    }
    fn unverified(mut self) -> Self {
        self.default = ToolOutcome::success(format!("{} done (not confirmed)", self.name));
        self
    }
    fn scripted(self, outcomes: Vec<ToolOutcome>) -> Self {
        *self.script.lock().unwrap() = outcomes.into();
        self
    }
    fn slow(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
    fn confirm(mut self, title: &'static str, detail: &'static str) -> Self {
        self.confirm = Some((title, detail));
        self
    }
    fn with_image(mut self, image: ToolImage) -> Self {
        self.image = Some(image);
        self
    }
    fn arc(self) -> Arc<Self> {
        Arc::new(self)
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Tool for MockTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::new(self.name, "mock tool", json!({"type": "object"}))
    }
    fn permission(&self) -> Permission {
        self.permission
    }
    fn confirm(&self, _args: &Value) -> Option<nexus_core::ConfirmRequest> {
        self.confirm.map(|(title, detail)| nexus_core::ConfirmRequest {
            title: title.to_string(),
            detail: detail.to_string(),
        })
    }
    async fn execute(&self, _args: Value, _ctx: &ToolContext) -> ToolOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        let mut out = self.script.lock().unwrap().pop_front().unwrap_or_else(|| self.default.clone());
        if out.image.is_none() {
            out.image = self.image.clone();
        }
        out
    }
}

struct MockProvider {
    responses: Mutex<VecDeque<String>>,
    calls: Mutex<Vec<CompletionRequest>>,
}

impl MockProvider {
    fn new(responses: Vec<&str>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(responses.into_iter().map(|s| s.to_string()).collect()),
            calls: Mutex::new(Vec::new()),
        })
    }
    fn calls(&self) -> Vec<CompletionRequest> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl AiProvider for MockProvider {
    fn name(&self) -> String {
        "Mock model".to_string()
    }
    fn is_local(&self) -> bool {
        true
    }
    async fn complete(&self, request: CompletionRequest) -> nexus_core::Result<CompletionResponse> {
        self.calls.lock().unwrap().push(request);
        let next = self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| "{}".to_string());
        Ok(CompletionResponse {
            content: Some(next),
            ..Default::default()
        })
    }
}

/// A small model: answers questions, never plans.
struct ChatOnlyModel(MockProvider);

#[async_trait]
impl AiProvider for ChatOnlyModel {
    fn name(&self) -> String {
        "Small model".to_string()
    }
    fn is_local(&self) -> bool {
        true
    }
    fn chat_only(&self) -> bool {
        true
    }
    async fn complete(&self, request: CompletionRequest) -> nexus_core::Result<CompletionResponse> {
        self.0.complete(request).await
    }
}

#[tokio::test]
async fn chat_only_model_answers_questions_and_leaves_commands_to_the_planner() {
    let launch = MockTool::ok("launch_app", Permission::AppControl).arc();
    let h = harness("chatonly", vec![launch], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);
    let model = Arc::new(ChatOnlyModel(MockProvider {
        responses: Mutex::new(["Paris.".to_string()].into()),
        calls: Mutex::new(Vec::new()),
    }));
    h.engine.set_provider(Some(model.clone()));

    let r = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r.steps_ok, 1);
    assert!(model.0.calls.lock().unwrap().is_empty(), "commands must not wait for the model");

    let r = h.engine.run_turn("c1", "What is the capital of France?", None).await;
    assert_eq!((r.status, r.reply.as_str()), (TaskStatus::Completed, "Paris."));
    let calls = model.0.calls.lock().unwrap();
    let size: usize = calls[0].messages.iter().filter_map(|m| m.content.as_ref()).map(|c| c.len()).sum();
    assert!(size < 2000, "the prompt must stay short: {size}");
}

struct Harness {
    engine: Arc<TaskEngine>,
    security: Arc<SecurityManager>,
    memory: Arc<MemoryStore>,
    events: EventBus,
    base: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn base_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nexus-engine-{tag}-{}", std::process::id()))
}

fn harness(
    tag: &str,
    tools: Vec<Arc<dyn Tool>>,
    approval: Arc<dyn ApprovalHandler>,
    config: EngineConfig,
) -> Harness {
    let base = base_dir(tag);
    let _ = std::fs::remove_dir_all(&base);
    let roots = PathRoots {
        home: base.clone(),
        desktop: base.join("Desktop"),
        documents: base.join("Documents"),
        downloads: base.join("Downloads"),
        app_data: base.join("AppData").join("NEXUS AI"),
        workspace: base.join("AppData").join("NEXUS AI").join("workspace"),
    };
    for d in roots.write_roots() {
        std::fs::create_dir_all(d).unwrap();
    }
    let db = Arc::new(Database::open_in_memory().unwrap());
    let security = Arc::new(SecurityManager::new(db.clone(), roots));
    let memory = Arc::new(MemoryStore::new(db));
    let registry = Arc::new(ToolRegistry::new());
    for tool in tools {
        registry.register(tool);
    }
    let events = EventBus::new();
    let engine = Arc::new(TaskEngine::new(
        registry,
        security.clone(),
        memory.clone(),
        events.clone(),
        approval,
        config,
    ));
    Harness {
        engine,
        security,
        memory,
        events,
        base,
    }
}

fn allow_all(h: &Harness) {
    for p in Permission::ALL {
        h.security.set_mode(p, PermissionMode::Always).unwrap();
    }
}

fn drain(rx: &mut Receiver<AgentEvent>) -> Vec<AgentEvent> {
    let mut out = Vec::new();
    loop {
        match rx.try_recv() {
            Ok(e) => out.push(e),
            Err(_) => break,
        }
    }
    out
}

fn variant_names(events: &[AgentEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|e| match e {
            AgentEvent::TurnStarted { .. } => "turn_started",
            AgentEvent::Status { .. } => "status",
            AgentEvent::PlanCreated { .. } => "plan_created",
            AgentEvent::StepUpdated { .. } => "step_updated",
            AgentEvent::ApprovalRequested { .. } => "approval_requested",
            AgentEvent::ApprovalResolved { .. } => "approval_resolved",
            AgentEvent::AssistantMessage { .. } => "assistant_message",
            AgentEvent::TaskFinished { .. } => "task_finished",
            AgentEvent::Screenshot { .. } => "screenshot",
            AgentEvent::VoiceState { .. } => "voice_state",
            AgentEvent::Transcript { .. } => "transcript",
            AgentEvent::Audit { .. } => "audit",
            AgentEvent::EmergencyStop { .. } => "emergency_stop",
            AgentEvent::Info { .. } => "info",
            AgentEvent::Error { .. } => "error",
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Offline mode
// ---------------------------------------------------------------------------

#[tokio::test]
async fn offline_plan_runs_tool_verifies_and_reports() {
    let launch = MockTool::ok("launch_app", Permission::AppControl).arc();
    let h = harness("offline", vec![launch.clone()], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);
    let mut rx = h.events.subscribe();

    let r = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert_eq!(r.steps_ok, 1);
    assert_eq!(r.steps_failed, 0);
    assert_eq!(r.verified, Some(true));
    assert!(r.task_id.is_some());
    assert!(r.reply.contains("Done."), "{}", r.reply);
    assert!(r.reply.contains("all were verified"), "{}", r.reply);
    assert!(r.reply.contains("Open Notepad"), "{}", r.reply);
    assert_eq!(launch.calls(), 1);

    let events = drain(&mut rx);
    let names = variant_names(&events);
    assert_eq!(names.first(), Some(&"turn_started"));
    assert!(names.contains(&"plan_created"));
    assert!(names.contains(&"step_updated"));
    assert!(names.contains(&"task_finished"));
    assert!(names.contains(&"assistant_message"));
    let plan = events.iter().find_map(|e| match e {
        AgentEvent::PlanCreated { source, steps, .. } => Some((source.clone(), steps.len())),
        _ => None,
    });
    assert_eq!(plan, Some(("offline".to_string(), 1)));
    assert!(matches!(events.last(), Some(AgentEvent::Status { phase, .. }) if phase == "idle"));

    // Conversation memory.
    let msgs = h.memory.messages("c1", 10).unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].role, "user");
    assert_eq!(msgs[1].role, "assistant");
    assert!(msgs[1].metadata.as_deref().unwrap().contains("\"status\":\"completed\""));

    // Task history and step details.
    let tasks = h.memory.task_runs(10).unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].status, "completed");
    let detail = h.memory.task_detail(&tasks[0].id).unwrap().unwrap();
    assert_eq!(detail.steps.len(), 1);
    assert_eq!(detail.steps[0].tool, "launch_app");
    assert_eq!(detail.steps[0].status, "completed");
    assert_eq!(detail.steps[0].verified, Some(true));
    assert_eq!(detail.steps[0].attempts, 1);

    // Audit log.
    let audit = h.security.recent_audit(100);
    assert!(audit.iter().any(|a| a.action == "task.started"));
    assert!(audit.iter().any(|a| a.action == "tool.execute" && a.outcome == "ok" && a.target.as_deref() == Some("launch_app")));
    assert!(audit.iter().any(|a| a.action == "task.finished" && a.outcome == "completed"));
}

#[tokio::test]
async fn no_provider_answers_conversation_offline() {
    let h = harness("chat", vec![], Arc::new(AutoApprove), EngineConfig::default());
    let r = h.engine.run_turn("c1", "Hello", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert!(r.task_id.is_none());
    assert!(r.reply.contains("I am NEXUS"), "{}", r.reply);
    assert_eq!(h.memory.messages("c1", 10).unwrap().len(), 2);
    assert!(h.memory.task_runs(10).unwrap().is_empty());
}

#[tokio::test]
async fn empty_instruction_is_rejected_politely() {
    let h = harness("empty", vec![], Arc::new(AutoApprove), EngineConfig::default());
    let r = h.engine.run_turn("c1", "   ", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert!(r.reply.contains("Please type"), "{}", r.reply);
    assert!(r.task_id.is_none());
}

// ---------------------------------------------------------------------------
// Permissions and confirmations
// ---------------------------------------------------------------------------

#[tokio::test]
async fn permission_prompt_allow_once_deny_and_always() {
    let tool = MockTool::ok("launch_app", Permission::AppControl).arc();
    let approver = Arc::new(ScriptedApprover::new([
        ApprovalDecision::AllowOnce,
        ApprovalDecision::Deny,
        ApprovalDecision::AllowAlways,
    ]));
    let h = harness("approval", vec![tool.clone()], approver.clone(), EngineConfig::default());

    // 1. Allow once: the step runs and the permission stays "ask".
    let r1 = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r1.status, TaskStatus::Completed);
    assert_eq!(h.security.permission_mode(Permission::AppControl), PermissionMode::Ask);

    // 2. Deny: the tool never runs.
    let r2 = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r2.status, TaskStatus::Failed);
    assert_eq!(r2.steps_failed, 1);
    assert!(r2.reply.contains("denied this permission"), "{}", r2.reply);
    assert_eq!(tool.calls(), 1);

    // 3. Always allow: the step runs and the permission is remembered.
    let r3 = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r3.status, TaskStatus::Completed);
    assert_eq!(h.security.permission_mode(Permission::AppControl), PermissionMode::Always);
    assert_eq!(tool.calls(), 2);

    // 4. The next run does not ask again.
    let r4 = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r4.status, TaskStatus::Completed);
    assert_eq!(tool.calls(), 3);
    assert_eq!(approver.requests().len(), 3);

    let requests = approver.requests();
    assert_eq!(requests[0].kind, ApprovalKind::Permission);
    assert_eq!(requests[0].permission, Some(Permission::AppControl));
    assert!(requests[0].can_remember);
    assert_eq!(requests[0].title, "Allow NEXUS to open, focus and close apps?");
    assert_eq!(requests[0].tool.as_deref(), Some("launch_app"));
    assert_eq!(requests[0].args_preview.as_deref(), Some("{\"app\":\"Notepad\"}"));

    let audit = h.security.recent_audit(200);
    assert!(audit.iter().any(|a| a.action == "permission.requested" && a.outcome == "deny"));
    assert!(audit.iter().any(|a| a.action == "permission.requested" && a.outcome == "allow_always"));
    assert!(audit.iter().any(|a| a.action == "tool.blocked" && a.outcome == "denied"));
}

#[tokio::test]
async fn denied_permission_is_blocked_without_a_prompt() {
    let tool = MockTool::ok("launch_app", Permission::AppControl).arc();
    let approver = Arc::new(ScriptedApprover::new([]));
    let h = harness("denied", vec![tool.clone()], approver.clone(), EngineConfig::default());
    h.security.set_mode(Permission::AppControl, PermissionMode::Denied).unwrap();

    let r = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r.status, TaskStatus::Failed);
    assert!(r.reply.contains("denied in Security settings"), "{}", r.reply);
    assert_eq!(tool.calls(), 0);
    assert!(approver.requests().is_empty());
}

#[tokio::test]
async fn destructive_tool_needs_a_confirmation_even_with_permission() {
    let del = MockTool::ok("delete_path", Permission::FileDelete)
        .confirm("Delete this file?", "NEXUS will delete notes.txt. This cannot be undone.")
        .arc();
    let approver = Arc::new(ScriptedApprover::new([ApprovalDecision::Deny, ApprovalDecision::AllowOnce]));
    let h = harness("confirm", vec![del.clone()], approver.clone(), EngineConfig::default());
    allow_all(&h);

    let r1 = h.engine.run_turn("c1", "Delete the file notes.txt", None).await;
    assert_eq!(r1.status, TaskStatus::Failed);
    assert!(r1.reply.contains("declined this action"), "{}", r1.reply);
    assert_eq!(del.calls(), 0);

    let r2 = h.engine.run_turn("c1", "Delete the file notes.txt", None).await;
    assert_eq!(r2.status, TaskStatus::Completed);
    assert_eq!(del.calls(), 1);

    let requests = approver.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].kind, ApprovalKind::Confirmation);
    assert!(!requests[0].can_remember);
    assert_eq!(requests[0].title, "Delete this file?");
    assert_eq!(requests[0].permission, None);
    assert!(requests[0].detail.contains("notes.txt"));
}

#[tokio::test]
async fn emergency_stop_blocks_new_turns() {
    let shot = MockTool::ok("screenshot", Permission::ScreenCapture).arc();
    let h = harness("estop", vec![shot.clone()], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);
    h.security.emergency_stop("test stop");

    let r = h.engine.run_turn("c1", "Take a screenshot", None).await;
    assert_eq!(r.status, TaskStatus::Cancelled);
    assert!(r.reply.contains("Emergency stop is active"), "{}", r.reply);
    assert!(r.task_id.is_none());
    assert_eq!(shot.calls(), 0);
    assert!(h.memory.task_runs(10).unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// Retries, timeouts and honest reporting
// ---------------------------------------------------------------------------

#[tokio::test]
async fn retryable_failure_is_retried_and_then_verified() {
    let tool = MockTool::ok("launch_app", Permission::AppControl)
        .scripted(vec![
            ToolOutcome::failure("the window is not ready yet", true),
            ToolOutcome::verified("Opened Notepad"),
        ])
        .arc();
    let mut config = EngineConfig::default();
    config.retry_delay = Duration::from_millis(1);
    let h = harness("retry", vec![tool.clone()], Arc::new(AutoApprove), config);
    allow_all(&h);
    let mut rx = h.events.subscribe();

    let r = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert_eq!(r.verified, Some(true));
    assert!(r.reply.contains("Opened Notepad"), "{}", r.reply);
    assert_eq!(tool.calls(), 2);

    let detail = h.memory.task_detail(r.task_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(detail.steps[0].attempts, 2);
    assert_eq!(detail.steps[0].verified, Some(true));

    let events = drain(&mut rx);
    assert!(events.iter().any(|e| matches!(e, AgentEvent::Info { message } if message.contains("Retrying"))));
}

#[tokio::test]
async fn non_retryable_failure_stops_the_remaining_steps() {
    let launch = MockTool::ok("launch_app", Permission::AppControl).arc();
    let typer = MockTool::ok("type_text", Permission::InputControl)
        .scripted(vec![ToolOutcome::failure("the editor lost focus", false)])
        .arc();
    let h = harness("stop", vec![launch.clone(), typer.clone()], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);

    let r = h.engine.run_turn("c1", "Open Notepad and type Hello", None).await;
    assert_eq!(r.status, TaskStatus::Partial);
    assert_eq!(r.steps_ok, 1);
    assert_eq!(r.steps_failed, 1);
    assert_eq!(r.verified, None);
    assert!(r.reply.contains("Partly done"), "{}", r.reply);
    assert!(r.reply.contains("the editor lost focus"), "{}", r.reply);
    assert_eq!(launch.calls(), 1);
    assert_eq!(typer.calls(), 1, "non-retryable failure must not be retried");

    let tasks = h.memory.task_runs(10).unwrap();
    assert_eq!(tasks[0].status, "partial");
    let detail = h.memory.task_detail(&tasks[0].id).unwrap().unwrap();
    assert_eq!(detail.steps.len(), 2);
    assert_eq!(detail.steps[1].status, "failed");
    assert_eq!(detail.steps[1].attempts, 1);
}

#[tokio::test]
async fn step_timeout_is_reported_and_retryable() {
    let slow = MockTool::ok("wait", Permission::SystemInfo).slow(Duration::from_millis(800)).arc();
    let mut config = EngineConfig::default();
    config.step_timeout = Duration::from_millis(60);
    config.max_retries = 1;
    config.retry_delay = Duration::from_millis(1);
    let h = harness("timeout", vec![slow.clone()], Arc::new(AutoApprove), config);
    allow_all(&h);

    let r = h.engine.run_turn("c1", "Wait 2 seconds", None).await;
    assert_eq!(r.status, TaskStatus::Failed);
    assert!(r.reply.contains("timed out"), "{}", r.reply);
    assert_eq!(slow.calls(), 2, "timeout should be attempted once and retried once");
    let detail = h.memory.task_detail(r.task_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(detail.steps[0].attempts, 2);
    assert_eq!(detail.steps[0].status, "failed");
}

#[tokio::test]
async fn unverified_success_is_reported_honestly() {
    let tool = MockTool::ok("launch_app", Permission::AppControl).unverified().arc();
    let h = harness("unverified", vec![tool], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);

    let r = h.engine.run_turn("c1", "Open Notepad", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert_eq!(r.verified, Some(false));
    assert!(r.reply.contains("not confirmed"), "{}", r.reply);
    assert!(!r.reply.contains("all were verified"), "{}", r.reply);
}

#[tokio::test]
async fn plan_is_limited_to_max_steps() {
    let wait_tool = MockTool::ok("wait", Permission::SystemInfo).arc();
    let mut config = EngineConfig::default();
    config.max_steps = 2;
    config.retry_delay = Duration::from_millis(1);
    let h = harness("limit", vec![wait_tool.clone()], Arc::new(AutoApprove), config);
    allow_all(&h);

    let r = h
        .engine
        .run_turn(
            "c1",
            "Wait 0.01 seconds, then wait 0.01 seconds, then wait 0.01 seconds",
            None,
        )
        .await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert_eq!(r.steps_ok, 2);
    assert_eq!(wait_tool.calls(), 2);
    assert!(r.reply.contains("limited to 2 steps"), "{}", r.reply);
}

#[tokio::test]
async fn screenshot_image_is_saved_and_emitted() {
    let base = base_dir("shot");
    let shots = base.join("shots");
    let img = ScreenImage::new(2, 2, 0, 0, vec![200; 16]);
    let tool = MockTool::ok("screenshot", Permission::ScreenCapture)
        .with_image(ToolImage::from_screen(&img).unwrap())
        .arc();
    let mut config = EngineConfig::default();
    config.screenshot_dir = Some(shots.clone());
    let h = harness("shot", vec![tool], Arc::new(AutoApprove), config);
    allow_all(&h);
    let mut rx = h.events.subscribe();

    let r = h.engine.run_turn("c1", "Take a screenshot", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    let events = drain(&mut rx);
    let shot = events.iter().find_map(|e| match e {
        AgentEvent::Screenshot { data_url, width, height, saved_path, .. } => {
            Some((data_url.clone(), *width, *height, saved_path.clone()))
        }
        _ => None,
    });
    let (data_url, width, height, saved_path) = shot.expect("screenshot event");
    assert!(data_url.starts_with("data:image/png;base64,"));
    assert_eq!((width, height), (2, 2));
    let saved = PathBuf::from(saved_path.expect("saved path"));
    assert!(saved.exists(), "screenshot file must exist");
    assert!(saved.starts_with(&shots));
    // Valid PNG signature.
    let bytes = std::fs::read(&saved).unwrap();
    assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
}

// ---------------------------------------------------------------------------
// Cancellation
// ---------------------------------------------------------------------------

#[tokio::test]
async fn cancel_current_stops_a_running_step() {
    let slow = MockTool::ok("screenshot", Permission::ScreenCapture)
        .slow(Duration::from_secs(10))
        .arc();
    let h = harness("cancel", vec![slow.clone()], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);
    let mut rx = h.events.subscribe();
    let engine = h.engine.clone();
    let task = tokio::spawn(async move { engine.run_turn("c1", "Take a screenshot", None).await });

    // Wait until the step is running.
    loop {
        let ev = timeout(Duration::from_secs(5), rx.recv()).await.expect("event in time").unwrap();
        if let AgentEvent::StepUpdated { status, .. } = &ev {
            if status == "running" {
                break;
            }
        }
    }
    assert!(h.engine.cancel_current());
    let r = timeout(Duration::from_secs(5), task)
        .await
        .expect("turn must stop quickly")
        .unwrap();
    assert_eq!(r.status, TaskStatus::Cancelled);
    assert!(r.reply.starts_with("Stopped."), "{}", r.reply);
    assert!(!h.engine.cancel_current(), "nothing is running any more");

    let tasks = h.memory.task_runs(10).unwrap();
    assert_eq!(tasks[0].status, "cancelled");
    let audit = h.security.recent_audit(100);
    assert!(audit.iter().any(|a| a.action == "tool.execute" && a.outcome == "cancelled"));
}

#[test]
fn a_stop_before_the_first_step_is_reported_as_stopped() {
    let plan = nexus_core::plan::plan_offline("Take a screenshot").unwrap();
    let report = nexus_core::report::build_report(&plan, &[], &[], true);
    assert!(report.starts_with("Stopped."), "{report}");
}

// ---------------------------------------------------------------------------
// Model-driven planning, fallback, recovery and summary
// ---------------------------------------------------------------------------

#[tokio::test]
async fn model_plan_executes_and_model_summarizes() {
    let tool = MockTool::ok("capture", Permission::ScreenCapture).arc();
    let provider = MockProvider::new(vec![
        r#"{"goal":"Do the thing","reply":"","steps":[{"tool":"capture","args":{"mode":"full"},"description":"Capture the thing"}]}"#,
        "All done: the thing was captured and verified.",
    ]);
    let h = harness("model", vec![tool.clone()], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);
    h.engine.set_provider(Some(provider.clone()));

    let r = h.engine.run_turn("c1", "Do the thing", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert_eq!(r.verified, Some(true));
    assert_eq!(r.reply, "All done: the thing was captured and verified.");
    assert_eq!(tool.calls(), 1);

    let calls = provider.calls();
    assert_eq!(calls.len(), 2, "one planning call, one summary call");
    let system = calls[0].messages[0].content.as_deref().unwrap();
    assert!(system.contains("\"capture\""), "tool catalog must be in the planner prompt");
    assert!(calls[0].messages[1].content.as_deref().unwrap().contains("Do the thing"));
    let summary_prompt = calls[1].messages[1].content.as_deref().unwrap();
    assert!(summary_prompt.contains("Capture the thing"));
    assert!(summary_prompt.contains("Capture the thing — capture worked") || summary_prompt.contains("camera") || summary_prompt.contains("Capture the thing"));

    let detail = h.memory.task_detail(r.task_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(detail.steps[0].tool, "capture");
    assert_eq!(detail.steps[0].args.as_deref(), Some("{\"mode\":\"full\"}"));
    assert_eq!(detail.run.plan.as_deref().unwrap().contains("\"source\":\"model\""), true);
}

#[tokio::test]
async fn model_chat_reply_creates_no_task() {
    let provider = MockProvider::new(vec![r#"{"reply":"Paris is the capital of France.","steps":[]}"#]);
    let h = harness("modelchat", vec![], Arc::new(AutoApprove), EngineConfig::default());
    h.engine.set_provider(Some(provider.clone()));

    let r = h.engine.run_turn("c1", "What is the capital of France?", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert!(r.task_id.is_none());
    assert_eq!(r.reply, "Paris is the capital of France.");
    assert_eq!(r.verified, None);
    assert!(h.memory.task_runs(10).unwrap().is_empty());
    assert_eq!(provider.calls().len(), 1, "no summary call for a chat reply");
}

#[tokio::test]
async fn bad_model_plan_falls_back_to_the_offline_planner() {
    let shot = MockTool::ok("screenshot", Permission::ScreenCapture).arc();
    let provider = MockProvider::new(vec!["Sorry, I cannot write JSON today."]);
    let h = harness("fallback", vec![shot.clone()], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);
    h.engine.set_provider(Some(provider.clone()));

    let r = h.engine.run_turn("c1", "Take a screenshot", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert_eq!(shot.calls(), 1);
    assert!(r.reply.contains("built-in offline planner"), "{}", r.reply);
    assert_eq!(provider.calls().len(), 1, "offline fallback must not call the model again");
}

#[tokio::test]
async fn bad_model_plan_without_offline_command_reports_the_error() {
    let provider = MockProvider::new(vec!["I am not JSON."]);
    let h = harness("plannerr", vec![], Arc::new(AutoApprove), EngineConfig::default());
    h.engine.set_provider(Some(provider.clone()));

    let r = h.engine.run_turn("c1", "Tell me a joke", None).await;
    assert_eq!(r.status, TaskStatus::Failed);
    assert!(r.task_id.is_none());
    assert!(r.reply.contains("could not reach the AI provider"), "{}", r.reply);
    assert!(r.reply.contains("Settings > AI Engine"), "{}", r.reply);
    assert!(h.memory.messages("c1", 10).unwrap().len() == 2);
}

#[tokio::test]
async fn unknown_tool_from_the_model_is_rejected() {
    let shot = MockTool::ok("screenshot", Permission::ScreenCapture).arc();
    let provider = MockProvider::new(vec![
        r#"{"steps":[{"tool":"format_disk","args":{},"description":"Do something bad"}]}"#,
    ]);
    let h = harness("unknown", vec![shot.clone()], Arc::new(AutoApprove), EngineConfig::default());
    allow_all(&h);
    h.engine.set_provider(Some(provider.clone()));

    let r = h.engine.run_turn("c1", "Take a screenshot", None).await;
    assert_eq!(r.status, TaskStatus::Completed);
    assert_eq!(shot.calls(), 1);
    assert!(r.reply.contains("unknown tool \"format_disk\""), "{}", r.reply);
}

#[tokio::test]
async fn failed_step_triggers_a_recovery_plan() {
    let flaky = MockTool::ok("flaky", Permission::SystemInfo)
        .scripted(vec![ToolOutcome::failure("the button moved", false)])
        .arc();
    let fix = MockTool::ok("fix", Permission::SystemInfo).arc();
    let provider = MockProvider::new(vec![
        r#"{"goal":"Do the thing","steps":[{"tool":"flaky","args":{},"description":"Try the flaky thing"}]}"#,
        r#"{"goal":"Do the thing","steps":[{"tool":"fix","args":{},"description":"Use the fallback way"}]}"#,
        "Recovered: the fallback way worked.",
    ]);
    let h = harness(
        "recovery",
        vec![flaky.clone(), fix.clone()],
        Arc::new(AutoApprove),
        EngineConfig::default(),
    );
    allow_all(&h);
    h.engine.set_provider(Some(provider.clone()));
    let mut rx = h.events.subscribe();

    let r = h.engine.run_turn("c1", "Do the thing", None).await;
    assert_eq!(r.status, TaskStatus::Partial);
    assert_eq!(r.steps_ok, 1);
    assert_eq!(r.steps_failed, 1);
    assert_eq!(r.reply, "Recovered: the fallback way worked.");
    assert_eq!(flaky.calls(), 1);
    assert_eq!(fix.calls(), 1);
    let calls = provider.calls();
    assert_eq!(calls.len(), 3, "plan, recovery plan, summary");
    let recovery_prompt = calls[1].messages[1].content.as_deref().unwrap();
    assert!(recovery_prompt.contains("the button moved"), "{recovery_prompt}");
    assert!(recovery_prompt.contains("Try the flaky thing"), "{recovery_prompt}");

    let events = drain(&mut rx);
    let sources: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::PlanCreated { source, .. } => Some(source.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(sources, vec!["model".to_string(), "recovery".to_string()]);
    let detail = h.memory.task_detail(r.task_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(detail.steps.len(), 2);
    assert_eq!(detail.steps[0].status, "failed");
    assert_eq!(detail.steps[1].tool, "fix");
    assert_eq!(detail.steps[1].status, "completed");
}
