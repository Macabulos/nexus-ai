//! Concrete NEXUS tools. Every tool checks permissions through the task
//! engine before it runs; tools validate their own arguments and never panic.

pub mod browser;
pub mod files;
pub mod input;
pub mod screen;
pub mod system;

use nexus_browser::{BrowserError, BrowserManager};
use nexus_computer::{Mark, Shape};
use nexus_core::{AgentEvent, ToolContext, ToolOutcome, ToolSpec};
use nexus_vision::VisionService;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Shared services the tools use.
pub struct Deps {
    pub vision: Arc<VisionService>,
    pub browser: Arc<BrowserManager>,
}

impl Deps {
    pub fn new(vision: Arc<VisionService>, browser: Arc<BrowserManager>) -> Arc<Self> {
        Arc::new(Self { vision, browser })
    }
}

pub(crate) fn req_str(args: &Value, key: &str) -> Result<String, String> {
    match args.get(key).and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => Ok(s.to_string()),
        Some(_) => Err(format!("Argument \"{key}\" is empty.")),
        None => Err(format!("Missing argument \"{key}\".")),
    }
}

pub(crate) fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub(crate) fn opt_bool(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

pub(crate) fn opt_u64(args: &Value, key: &str, default: u64, min: u64, max: u64) -> u64 {
    args.get(key)
        .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
        .unwrap_or(default)
        .clamp(min, max)
}

pub(crate) fn opt_f64(args: &Value, key: &str, default: f64, min: f64, max: f64) -> f64 {
    args.get(key)
        .and_then(|v| v.as_f64())
        .unwrap_or(default)
        .clamp(min, max)
}

pub(crate) fn opt_i64(args: &Value, key: &str) -> Option<i64> {
    args.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f.round() as i64)))
}

pub(crate) fn invalid(message: impl Into<String>) -> ToolOutcome {
    ToolOutcome::failure(message, false)
}

pub(crate) fn schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
    })
}

pub(crate) fn spec(name: &str, description: &str, parameters: Value) -> ToolSpec {
    ToolSpec::new(name, description, parameters)
}

/// Map a browser error to a tool outcome. Connection problems can be retried;
/// bad URLs, missing elements and script errors cannot.
pub(crate) fn browser_failure(err: BrowserError) -> ToolOutcome {
    let retryable = matches!(err, BrowserError::Cdp(_));
    ToolOutcome::failure(err.to_string(), retryable)
}

pub(crate) fn cancelled(ctx: &ToolContext) -> Option<ToolOutcome> {
    if ctx.cancel.is_cancelled() {
        Some(ToolOutcome::failure("Stopped before the step finished.", false))
    } else {
        None
    }
}

/// How long a step waits for the user before it gives up. It stays below the engine's step timeout,
/// because a repeated step would type its text again.
const USER_WAIT: Duration = Duration::from_secs(45);

/// Lets the user take over the mouse and keyboard: waits until they pause.
pub(crate) struct Turn {
    window: Option<isize>,
    deadline: Instant,
}

impl Turn {
    pub(crate) fn new() -> Self {
        Self { window: nexus_computer::foreground_window().map(|w| w.hwnd), deadline: Instant::now() + USER_WAIT }
    }

    /// Returns the reason when the step must not go on. With `same_window` it also stops when the
    /// user went to another window, so the keys do not land there.
    pub(crate) async fn wait(&self, ctx: &ToolContext, same_window: bool) -> Result<(), ToolOutcome> {
        if !nexus_computer::user_active() {
            return cancelled(ctx).map_or(Ok(()), Err);
        }
        let status = |phase: &str, message: &str| {
            ctx.events.emit(AgentEvent::Status { phase: phase.to_string(), message: message.to_string() });
        };
        status("paused", "You took over. NEXUS continues when you pause.");
        while nexus_computer::user_active() {
            if Instant::now() > self.deadline {
                return Err(ToolOutcome::failure("You kept using the mouse or keyboard, so NEXUS stopped this step.", false));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if let Some(stop) = cancelled(ctx) {
            return Err(stop);
        }
        if same_window {
            self.check_window()?;
        }
        status("executing", "Continuing…");
        Ok(())
    }

    pub(crate) fn check_window(&self) -> Result<(), ToolOutcome> {
        if nexus_computer::foreground_window().map(|w| w.hwnd) == self.window {
            Ok(())
        } else {
            Err(ToolOutcome::failure("Another window opened, so NEXUS stopped typing.", false))
        }
    }
}

/// Click when the user is not using the mouse, and show where.
pub(crate) async fn click_at(
    ctx: &ToolContext,
    (x, y): (i32, i32),
    button: nexus_computer::MouseButton,
    double: bool,
) -> Result<(), ToolOutcome> {
    Turn::new().wait(ctx, false).await?;
    let ring = Mark { shape: Shape::Circle, x: x - 14, y: y - 14, width: 28, height: 28, text: String::new() };
    let _ = nexus_computer::draw(ring, Duration::from_millis(900));
    match tokio::task::spawn_blocking(move || nexus_computer::click(x, y, button, double)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(ToolOutcome::failure(e.to_string(), true)),
        Err(e) => Err(ToolOutcome::failure(format!("Click task failed: {e}"), true)),
    }
}

pub(crate) fn short(text: &str, max: usize) -> String {
    nexus_core::truncate_chars(text, max)
}
