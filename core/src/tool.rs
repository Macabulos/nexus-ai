//! Tool abstraction and registry used by the task engine.

use crate::events::EventBus;
use crate::types::ToolSpec;
use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use nexus_memory::MemoryStore;
use nexus_security::{Permission, SecurityManager};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tokio_util::sync::CancellationToken;

/// Services and state a tool can use while it runs.
#[derive(Clone)]
pub struct ToolContext {
    pub security: Arc<SecurityManager>,
    pub memory: Arc<MemoryStore>,
    pub events: EventBus,
    pub cancel: CancellationToken,
    pub task_id: String,
    pub conversation_id: String,
}

impl ToolContext {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled() || self.security.is_emergency_stopped()
    }
}

/// A screenshot or other image produced by a tool.
#[derive(Debug, Clone)]
pub struct ToolImage {
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

impl ToolImage {
    pub fn from_screen(image: &crate::image::ScreenImage) -> Result<Self, String> {
        let png = image.png_bytes()?;
        Ok(Self {
            data_url: format!("data:image/png;base64,{}", STANDARD.encode(&png)),
            width: image.width,
            height: image.height,
            png,
        })
    }

    pub fn from_png_base64(width: u32, height: u32, base64_png: &str) -> Result<Self, String> {
        let png = STANDARD
            .decode(base64_png)
            .map_err(|e| format!("Invalid image data: {e}"))?;
        Ok(Self {
            data_url: format!("data:image/png;base64,{}", STANDARD.encode(&png)),
            width,
            height,
            png,
        })
    }
}

/// Result of one tool call.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolOutcome {
    /// True when the tool did what it was asked to do.
    pub ok: bool,
    /// True only when the tool confirmed the result with an independent check.
    pub verified: bool,
    /// One or two sentences for the user.
    pub summary: String,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub error: Option<String>,
    /// True when trying again can help (for example a window that is not ready).
    #[serde(default)]
    pub retryable: bool,
    #[serde(skip)]
    pub image: Option<ToolImage>,
}

impl ToolOutcome {
    pub fn success(summary: impl Into<String>) -> Self {
        Self {
            ok: true,
            verified: false,
            summary: summary.into(),
            data: Value::Null,
            error: None,
            retryable: false,
            image: None,
        }
    }

    pub fn verified(summary: impl Into<String>) -> Self {
        Self {
            ok: true,
            verified: true,
            summary: summary.into(),
            data: Value::Null,
            error: None,
            retryable: false,
            image: None,
        }
    }

    pub fn failure(error: impl Into<String>, retryable: bool) -> Self {
        let error = error.into();
        Self {
            ok: false,
            verified: false,
            summary: error.clone(),
            data: Value::Null,
            error: Some(error),
            retryable,
            image: None,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = data;
        self
    }

    pub fn with_image(mut self, image: ToolImage) -> Self {
        self.image = Some(image);
        self
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }
}

/// A final yes/no question the engine asks before a sensitive tool runs.
#[derive(Debug, Clone)]
pub struct ConfirmRequest {
    pub title: String,
    pub detail: String,
}

/// One capability the agent can call.
#[async_trait]
pub trait Tool: Send + Sync {
    /// Name, description and JSON schema of the arguments.
    fn spec(&self) -> ToolSpec;

    /// Permission that must be granted before this tool runs.
    fn permission(&self) -> Permission;

    /// Optional final confirmation (delete, close, submit, remember).
    fn confirm(&self, _args: &Value) -> Option<ConfirmRequest> {
        None
    }

    /// Run the tool. Never panic: return `ToolOutcome::failure` instead.
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome;
}

/// Name -> tool map in registration order.
#[derive(Default)]
pub struct ToolRegistry {
    tools: RwLock<HashMap<String, Arc<dyn Tool>>>,
    order: RwLock<Vec<String>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, tool: Arc<dyn Tool>) {
        let name = tool.spec().name;
        self.tools.write().unwrap().insert(name.clone(), tool);
        let mut order = self.order.write().unwrap();
        if !order.contains(&name) {
            order.push(name);
        }
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.read().unwrap().get(name).cloned()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        let tools = self.tools.read().unwrap();
        self.order
            .read()
            .unwrap()
            .iter()
            .filter_map(|n| tools.get(n).map(|t| t.spec()))
            .collect()
    }

    pub fn names(&self) -> Vec<String> {
        self.order.read().unwrap().clone()
    }

    pub fn len(&self) -> usize {
        self.order.read().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
