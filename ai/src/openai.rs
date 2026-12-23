//! OpenAI-compatible chat provider.
//!
//! Works with any endpoint that speaks the OpenAI `/chat/completions` format:
//! OpenAI, OpenRouter, Groq, LM Studio, llama.cpp server, Ollama (`/v1`), and
//! other compatible servers.

use async_trait::async_trait;
use nexus_core::{
    AiProvider, CompletionRequest, CompletionResponse, NexusError, Result, Role, ToolCall, ToolSpec,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub struct OpenAiCompatProvider {
    base_url: String,
    api_key: Option<String>,
    model: String,
    json_mode: bool,
    local: bool,
    chat_only: bool,
    http: reqwest::Client,
}

impl OpenAiCompatProvider {
    /// Create a provider. `base_url` must include the API version path, for
    /// example `http://127.0.0.1:1234/v1` or `https://api.openai.com/v1`.
    pub fn new(
        base_url: &str,
        api_key: Option<&str>,
        model: &str,
        json_mode: bool,
        timeout_secs: u64,
        local: bool,
    ) -> Result<Self> {
        let base = base_url.trim().trim_end_matches('/').to_string();
        if base.is_empty() {
            return Err(NexusError::ai("The provider URL is empty."));
        }
        let parsed = reqwest::Url::parse(&base).map_err(|e| NexusError::ai(format!("The provider URL is not valid: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(NexusError::ai("The provider URL must start with http:// or https://."));
        }
        if model.trim().is_empty() {
            return Err(NexusError::ai("The model name is empty."));
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(timeout_secs.clamp(5, 600)))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| NexusError::ai(format!("Could not create the HTTP client: {e}")))?;
        Ok(Self {
            base_url: base,
            api_key: api_key.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            model: model.trim().to_string(),
            json_mode,
            local,
            chat_only: false,
            http,
        })
    }

    /// The small model that NEXUS starts itself: chat only, and worth waiting for while it loads.
    pub fn chat_only(mut self) -> Self {
        self.chat_only = true;
        self
    }

    async fn send_when_loaded(&self, body: &Value) -> Result<Value> {
        let started = Instant::now();
        loop {
            match self.send(body).await {
                Err(e)
                    if self.chat_only
                        && started.elapsed() < Duration::from_secs(40)
                        && (e.message.contains("Could not reach") || e.message.contains("HTTP 503")) =>
                {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                result => return result,
            }
        }
    }

    fn endpoint(&self) -> String {
        if self.base_url.ends_with("/chat/completions") {
            self.base_url.clone()
        } else {
            format!("{}/chat/completions", self.base_url)
        }
    }

    async fn send(&self, body: &Value) -> Result<Value> {
        let mut request = self
            .http
            .post(self.endpoint())
            .header("Content-Type", "application/json")
            .json(body);
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.map_err(|e| {
            if e.is_timeout() {
                NexusError::timeout(format!("The AI provider did not answer in time: {e}"))
            } else {
                NexusError::ai(format!("Could not reach the AI provider: {e}"))
            }
        })?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| NexusError::ai(format!("Could not read the provider reply: {e}")))?;
        if !status.is_success() {
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .and_then(|m| m.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| text.chars().take(300).collect());
            let code = status.as_u16();
            let hint = match code {
                401 | 403 => " Check the API key.",
                404 => " Check the base URL and the model name.",
                429 => " The provider is rate limiting requests.",
                _ => "",
            };
            return Err(NexusError::ai(format!(
                "The AI provider returned HTTP {code}: {detail}.{hint}"
            )));
        }
        serde_json::from_str(&text).map_err(|e| NexusError::ai(format!("The AI provider returned invalid JSON: {e}")))
    }

    fn build_body(&self, request: &CompletionRequest, use_json_mode: bool) -> Value {
        let messages: Vec<Value> = request
            .messages
            .iter()
            .map(|m| {
                let role = match m.role {
                    Role::System => "system",
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::Tool => "tool",
                };
                let mut obj = json!({ "role": role });
                match &m.content {
                    Some(content) => obj["content"] = json!(content),
                    None if m.role == Role::Assistant && !m.tool_calls.is_empty() => obj["content"] = Value::Null,
                    None => obj["content"] = json!(""),
                }
                if !m.tool_calls.is_empty() {
                    obj["tool_calls"] = json!(m
                        .tool_calls
                        .iter()
                        .map(|tc| json!({
                            "id": tc.id,
                            "type": "function",
                            "function": { "name": tc.name, "arguments": tc.arguments }
                        }))
                        .collect::<Vec<_>>());
                }
                if let Some(id) = &m.tool_call_id {
                    obj["tool_call_id"] = json!(id);
                }
                obj
            })
            .collect();

        let mut body = json!({
            "model": self.model,
            "messages": messages,
            "stream": false,
        });
        if let Some(temperature) = request.temperature {
            body["temperature"] = json!(temperature);
        }
        if let Some(max_tokens) = request.max_tokens {
            body["max_tokens"] = json!(max_tokens);
        }
        if !request.tools.is_empty() {
            body["tools"] = json!(request
                .tools
                .iter()
                .map(|t: &ToolSpec| json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    }
                }))
                .collect::<Vec<_>>());
            body["tool_choice"] = json!("auto");
        }
        if use_json_mode {
            body["response_format"] = json!({ "type": "json_object" });
        }
        body
    }
}

fn extract_content(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => {
            if s.trim().is_empty() {
                None
            } else {
                Some(s.clone())
            }
        }
        Some(Value::Array(parts)) => {
            let joined: String = parts
                .iter()
                .filter_map(|p| {
                    p.get("text")
                        .or_else(|| p.get("content"))
                        .and_then(|t| t.as_str())
                })
                .collect::<Vec<_>>()
                .join("\n");
            if joined.trim().is_empty() {
                None
            } else {
                Some(joined)
            }
        }
        _ => None,
    }
}

/// Convert an OpenAI-style response object into a [`CompletionResponse`].
pub fn parse_completion(value: &Value, fallback_model: &str) -> Result<CompletionResponse> {
    let Some(choices) = value.get("choices").and_then(|c| c.as_array()) else {
        let detail = value
            .pointer("/error/message")
            .and_then(|m| m.as_str())
            .map(|m| format!(" Provider error: {m}"))
            .unwrap_or_default();
        return Err(NexusError::ai(format!(
            "The AI provider reply has no choices.{detail}"
        )));
    };
    let Some(first) = choices.first() else {
        return Err(NexusError::ai("The AI provider returned an empty choices list."));
    };
    let message = first.get("message").cloned().unwrap_or(Value::Null);
    let finish_reason = first
        .get("finish_reason")
        .and_then(|f| f.as_str())
        .map(|s| s.to_string());
    let content = extract_content(message.get("content")).or_else(|| {
        // Some local servers use "text" for non-chat responses.
        first.get("text").and_then(|t| t.as_str()).map(|s| s.to_string())
    });
    let mut tool_calls = Vec::new();
    if let Some(calls) = message.get("tool_calls").and_then(|t| t.as_array()) {
        for (i, call) in calls.iter().enumerate() {
            let id = call
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("call_{i}"));
            let name = call
                .pointer("/function/name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let arguments = match call.pointer("/function/arguments") {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => "{}".to_string(),
            };
            if !name.is_empty() {
                tool_calls.push(ToolCall { id, name, arguments });
            }
        }
    }
    Ok(CompletionResponse {
        content,
        tool_calls,
        finish_reason,
        model: value
            .get("model")
            .and_then(|m| m.as_str())
            .map(|s| s.to_string())
            .or_else(|| Some(fallback_model.to_string())),
    })
}

#[async_trait]
impl AiProvider for OpenAiCompatProvider {
    fn name(&self) -> String {
        format!(
            "{} · {}",
            if self.local { "Local model" } else { "AI model" },
            self.model
        )
    }

    fn is_local(&self) -> bool {
        self.local
    }

    fn chat_only(&self) -> bool {
        self.chat_only
    }

    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let use_json = self.json_mode && request.tools.is_empty();
        let body = self.build_body(&request, use_json);
        let value = match self.send_when_loaded(&body).await {
            Ok(value) => value,
            // Some local servers reject response_format. Retry once without it.
            Err(err) if use_json && err.message.contains("HTTP 400") => {
                let body = self.build_body(&request, false);
                self.send(&body).await?
            }
            Err(err) => return Err(err),
        };
        parse_completion(&value, &self.model)
    }
}
