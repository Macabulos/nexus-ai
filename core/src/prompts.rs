//! Prompts sent to the AI model for planning, recovery and reporting.

use crate::engine::ExecutedStep;
use crate::plan::{truncate_chars, PlanStep};
use crate::types::ToolSpec;
use nexus_database::MessageRecord;
use nexus_memory::ContextBundle;
use serde_json::json;

fn context_block(context: &ContextBundle, current_instruction: Option<&str>) -> String {
    let mut lines: Vec<String> = Vec::new();
    if !context.preferences.is_empty() {
        lines.push("User preferences (approved):".to_string());
        for p in context.preferences.iter().take(12) {
            lines.push(format!("- {}", truncate_chars(&p.value.replace('\n', " "), 200)));
        }
    }
    if !context.recent_tasks.is_empty() {
        lines.push("Recent tasks:".to_string());
        for t in context.recent_tasks.iter().take(6) {
            lines.push(format!("- {} [{}]", truncate_chars(&t.title, 80), t.status));
        }
    }
    let mut msgs: Vec<&MessageRecord> = context.conversation.iter().collect();
    if let Some(cur) = current_instruction {
        if let Some(last) = msgs.last() {
            if last.role == "user" && last.content.trim() == cur.trim() {
                msgs.pop();
            }
        }
    }
    let recent: Vec<&MessageRecord> = msgs.iter().rev().take(8).rev().cloned().collect();
    if !recent.is_empty() {
        lines.push("Recent conversation:".to_string());
        for m in recent {
            let who = if m.role == "user" { "User" } else { "NEXUS" };
            lines.push(format!("{who}: {}", truncate_chars(&m.content.replace('\n', " "), 400)));
        }
    }
    lines.join("\n")
}

/// System prompt for the planner and the recovery planner.
pub fn planner_system_prompt(specs: &[ToolSpec]) -> String {
    let tools = serde_json::to_string(specs).unwrap_or_else(|_| "[]".to_string());
    format!(
        r#"You are NEXUS, an AI computer assistant that controls a Windows desktop for the user.
Turn the user's request into a short plan of tool calls.

Reply with ONLY one JSON object (no markdown, no code fence, no text around it):
{{"goal": "short goal", "reply": "", "steps": [{{"tool": "tool_name", "args": {{}}, "description": "short label"}}]}}

Rules:
- If the request is a question, greeting or chat that needs no computer action, put the answer in "reply" and use an empty "steps" list.
- If the request needs actions, put a short plan in "steps" and leave "reply" empty. NEXUS writes the final report itself.
- Each step calls exactly one tool from the list below. Never invent tools or arguments.
- Use the smallest number of steps. Do not add a step that repeats an earlier successful step.
- Prefer reading UI controls (find_elements, click_element, set_element_text) over raw coordinates.
- Paths may use these tokens: {{desktop}}, {{documents}}, {{downloads}}, {{home}}, {{workspace}}.
- For browser tasks use the browser_* tools. browser_search searches the web; browser_open opens a URL.
- For deleting files, closing apps, submitting forms or saving preferences, NEXUS asks the user first. Do not ask for confirmation in the plan itself.
- If an important detail is missing, choose a sensible default. Never ask the user a question inside the plan.

Available tools (JSON array with name, description and parameters):
{tools}"#
    )
}

pub fn planner_user_prompt(instruction: &str, context: &ContextBundle) -> String {
    let ctx = context_block(context, Some(instruction));
    let mut out = String::new();
    if !ctx.is_empty() {
        out.push_str(&ctx);
        out.push_str("\n\n");
    }
    out.push_str("User request:\n");
    out.push_str(instruction);
    out
}

pub const CHAT_ONLY_SYSTEM_PROMPT: &str = "You are NEXUS, a friendly assistant on the user's PC. Answer in at most three short sentences. You cannot do computer actions in this answer, so never say that you did one. If the user wants an action, tell them to say a direct command such as \"Take a screenshot\" or \"Open notepad\". If you are not sure, say so.";

/// Question plus the last few messages, for models that only chat.
pub fn chat_user_prompt(instruction: &str, context: &ContextBundle) -> String {
    let mut recent: Vec<&MessageRecord> = context.conversation.iter().collect();
    if recent.last().is_some_and(|m| m.role == "user" && m.content.trim() == instruction.trim()) {
        recent.pop();
    }
    let mut out = String::new();
    for m in recent.iter().skip(recent.len().saturating_sub(4)) {
        let who = if m.role == "user" { "User" } else { "NEXUS" };
        out.push_str(&format!("{who}: {}\n", truncate_chars(&m.content.replace('\n', " "), 200)));
    }
    if !out.is_empty() {
        out.insert_str(0, "Earlier messages:\n");
        out.push_str("\nAnswer this now:\n");
    }
    out.push_str(instruction);
    out
}

/// User prompt for a recovery plan after a failed step.
pub fn recovery_user_prompt(
    instruction: &str,
    executed: &[ExecutedStep],
    remaining: &[PlanStep],
    failure: &str,
) -> String {
    let done: Vec<_> = executed
        .iter()
        .map(|s| {
            json!({
                "step": s.step.label(),
                "tool": s.step.tool,
                "status": s.status.as_str(),
                "summary": truncate_chars(&s.summary, 200),
            })
        })
        .collect();
    let left: Vec<_> = remaining
        .iter()
        .map(|s| json!({"tool": s.tool, "args": s.args, "description": s.description}))
        .collect();
    format!(
        "Original user request:\n{instruction}\n\nSteps already tried:\n{}\n\nFailure:\n{}\n\nPlanned steps not run yet:\n{}\n\nGive a recovery plan as one JSON object with the same schema. Use only the tools from the system message. Do not repeat steps that already succeeded. If the goal can still be reached with a different approach, put the new steps in \"steps\". If no recovery is possible, return an empty \"steps\" list and a short explanation in \"reply\".",
        serde_json::to_string_pretty(&done).unwrap_or_else(|_| "[]".into()),
        truncate_chars(failure, 400),
        serde_json::to_string_pretty(&left).unwrap_or_else(|_| "[]".into()),
    )
}

/// User prompt for the final natural-language report.
pub fn summary_user_prompt(
    instruction: &str,
    executed: &[ExecutedStep],
    draft_report: &str,
    notes: &[String],
) -> String {
    let facts: Vec<_> = executed
        .iter()
        .map(|s| {
            json!({
                "step": s.step.label(),
                "tool": s.step.tool,
                "status": s.status.as_str(),
                "verified": s.verified,
                "summary": truncate_chars(&s.summary, 500),
                "error": s.error.as_ref().map(|e| truncate_chars(e, 300)),
                "attempts": s.attempts,
            })
        })
        .collect();
    format!(
        "Original user request:\n{instruction}\n\nStep results (facts from NEXUS):\n{}\n\nBuilt-in report:\n{draft_report}\n\nNotes:\n{}\n\nWrite the final answer for the user. Use only these facts. Be short: three sentences at most, or a short list when it helps. If a step is unverified, do not say it was confirmed. If something failed or was skipped, say so plainly. Reply with plain text only, no markdown fences.",
        serde_json::to_string_pretty(&facts).unwrap_or_else(|_| "[]".into()),
        if notes.is_empty() {
            "(none)".to_string()
        } else {
            notes.join("\n")
        }
    )
}
