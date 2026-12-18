//! NEXUS core: provider-independent types, the tool abstraction, the task
//! engine, the offline planner and result reporting.

pub mod approval;
pub mod engine;
pub mod error;
pub mod events;
pub mod image;
pub mod plan;
pub mod prompts;
pub mod report;
pub mod tool;
pub mod types;

pub use approval::{
    ApprovalDecision, ApprovalHandler, ApprovalKind, ApprovalRequest, AutoApprove, AutoDeny, ScriptedApprover,
};
pub use engine::{EngineConfig, ExecutedStep, StepStatus, TaskEngine, TaskStatus, TurnResult};
pub use error::{ErrorKind, NexusError, Result};
pub use events::{AgentEvent, EventBus};
pub use image::ScreenImage;
pub use plan::{offline_reply, parse_plan_json, plan_offline, truncate_chars, PlanSource, PlanStep, TaskPlan};
pub use tool::{
    ConfirmRequest, Tool, ToolContext, ToolImage, ToolOutcome, ToolRegistry,
};
pub use types::{AiProvider, ChatMessage, CompletionRequest, CompletionResponse, Role, ToolCall, ToolSpec};
