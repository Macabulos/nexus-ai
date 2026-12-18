//! Deterministic result report. Used directly in offline mode and as the
//! fact base for the model's final answer.

use crate::engine::{ExecutedStep, StepStatus};
use crate::plan::{truncate_chars, TaskPlan};

/// Build the plain-text report for a finished plan.
pub fn build_report(plan: &TaskPlan, executed: &[ExecutedStep], notes: &[String]) -> String {
    let ok = executed.iter().filter(|s| s.status == StepStatus::Completed).count();
    let total_done = executed.len();
    let failed = total_done - ok;
    let verified = executed
        .iter()
        .filter(|s| s.status == StepStatus::Completed && s.verified == Some(true))
        .count();
    let cancelled = executed.iter().any(|s| s.status == StepStatus::Cancelled);
    let skipped = plan.steps.len().saturating_sub(total_done);

    let mut lines = Vec::new();
    if cancelled {
        lines.push(format!(
            "Stopped. {ok} steps finished before the stop, {failed} failed."
        ));
    } else if failed == 0 && ok > 0 {
        if verified == ok {
            lines.push(format!("Done. {ok} of {ok} steps succeeded and all were verified."));
        } else {
            lines.push(format!(
                "Done. {ok} of {ok} steps succeeded; {verified} verified by NEXUS, {} not confirmed.",
                ok - verified
            ));
        }
    } else if ok > 0 {
        lines.push(format!(
            "Partly done. {ok} steps succeeded, {failed} did not, {verified} verified."
        ));
    } else {
        lines.push("The task did not complete. No step succeeded.".to_string());
    }

    for step in executed {
        let mark = match step.status {
            StepStatus::Completed => {
                if step.verified == Some(true) {
                    "✓"
                } else {
                    "•"
                }
            }
            StepStatus::Failed => "✗",
            StepStatus::Denied => "⊘",
            StepStatus::Cancelled => "■",
            StepStatus::Running | StepStatus::Skipped => "…",
        };
        let summary = step.summary.trim();
        if summary.is_empty() {
            lines.push(format!("{mark} {}", step.step.label()));
        } else {
            lines.push(format!("{mark} {} — {}", step.step.label(), truncate_chars(summary, 1200)));
        }
    }

    for note in notes {
        let note = note.trim();
        if !note.is_empty() {
            lines.push(format!("Note: {note}"));
        }
    }
    if skipped > 0 && !cancelled && failed > 0 {
        lines.push(format!("Note: {skipped} planned steps were not started."));
    }
    lines.join("\n")
}
