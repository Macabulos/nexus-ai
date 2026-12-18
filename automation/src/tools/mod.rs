//! Concrete NEXUS tools. Every tool checks permissions through the task
//! engine before it runs; tools validate their own arguments and never panic.

pub mod browser;
pub mod files;
pub mod input;
pub mod screen;
pub mod system;

use nexus_browser::{BrowserError, BrowserManager};
use nexus_core::{ToolOutcome, ToolSpec};
use nexus_vision::VisionService;
use serde_json::{json, Value};
use std::sync::Arc;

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

pub(crate) fn cancelled(ctx: &nexus_core::ToolContext) -> Option<ToolOutcome> {
    if ctx.cancel.is_cancelled() {
        Some(ToolOutcome::failure("Stopped before the step finished.", false))
    } else {
        None
    }
}

pub(crate) fn short(text: &str, max: usize) -> String {
    nexus_core::truncate_chars(text, max)
}
