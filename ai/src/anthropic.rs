//! Anthropic (Claude) provider using the native Messages API.
//!
//! Claude does not speak the OpenAI `/chat/completions` format, so NEXUS maps its own messages and
//! tool calls to Anthropic's `/v1/messages` format here: system prompt, `tool_use` blocks and
//! `tool_result` blocks. The task engine never sees the difference.

use async_trait::async_trait;
use nexus_core::{AiProvider, CompletionRequest, CompletionResponse, NexusError, Result, Role, ToolCall};
use serde_json::{json, Value};
use std::time::Duration;

const API_VERSION: &str = "2023-06-01";
const DEFAULT_MAX_TOKENS: u32 = 4096;

pub struct AnthropicProvider {
    base_url: String,
    api_key: String,
    model: String,
    http: reqwest::Client,
}

/// The API rejects empty text, so blank content is replaced by a short placeholder.
fn non_empty(text: Option<&str>) -> String {
    match text.map(str::trim) {
        Some(t) if !t.is_empty() => text.unwrap_or_default().to_string(),
        _ => "(empty)".to_string(),
    }
}

impl AnthropicProvider {
    /// `base_url` includes the version path, for example `https://api.anthropic.com/v1`.
    pub fn new(base_url: &str, api_key: &str, model: &str, timeout_secs: u64) -> Result<Self> {
        let base = base_url.trim().trim_end_matches('/').to_string();
        let parsed = reqwest::Url::parse(&base).map_err(|e| NexusError::ai(format!("The provider URL is not valid: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(NexusError::ai("The provider URL must start with http:// or https://."));
        }
        if api_key.trim().is_empty() {
            return Err(NexusError::ai("Claude needs an API key."));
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
            api_key: api_key.trim().to_string(),
            model: model.trim().to_string(),
            http,
        })
    }

    fn endpoint(&self) -> String {
        if self.base_url.ends_with("/messages") {
            self.base_url.clone()
        } else {
            format!("{}/messages", self.base_url)
        }
    }

    /// Map a NEXUS completion request to an Anthropic Messages request body.
    /// shortcut: `temperature` is not sent, because newer Claude models reject sampling parameters; add it per model if needed.
    pub fn build_body(&self, request: &CompletionRequest) -> Value {
        let mut system: Vec<String> = Vec::new();
        let mut messages: Vec<Value> = Vec::new();
        for m in &request.messages {
            match m.role {
                Role::System => {
                    if let Some(text) = m.content.as_deref().filter(|t| !t.trim().is_empty()) {
                        system.push(text.to_string());
                    }
                }
                Role::User => messages.push(json!({ "role": "user", "content": non_empty(m.content.as_deref()) })),
                Role::Assistant => {
                    let mut blocks: Vec<Value> = Vec::new();
                    if let Some(text) = m.content.as_deref().filter(|t| !t.trim().is_empty()) {
                        blocks.push(json!({ "type": "text", "text": text }));
                    }
                    for call in &m.tool_calls {
                        let input = serde_json::from_str::<Value>(&call.arguments)
                            .ok()
                            .filter(Value::is_object)
                            .unwrap_or_else(|| json!({}));
                        blocks.push(json!({ "type": "tool_use", "id": call.id, "name": call.name, "input": input }));
                    }
                    if blocks.is_empty() {
                        blocks.push(json!({ "type": "text", "text": "(empty)" }));
                    }
                    messages.push(json!({ "role": "assistant", "content": blocks }));
                }
                Role::Tool => {
                    let block = json!({
                        "type": "tool_result",
                        "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                        "content": non_empty(m.content.as_deref()),
                    });
                    // All results for one assistant turn must share a single user message.
                    // A user message with array content is always a tool-result message (plain user text is a string).
                    if let Some(parts) = messages.last_mut().filter(|l| l["role"] == "user").and_then(|l| l["content"].as_array_mut()) {
                        parts.push(block);
                    } else {
                        messages.push(json!({ "role": "user", "content": [block] }));
                    }
                }
            }
        }
        let mut body = json!({
            "model": self.model,
            "max_tokens": request.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
            "messages": messages,
        });
        if !system.is_empty() {
            body["system"] = json!(system.join("\n\n"));
        }
        if !request.tools.is_empty() {
            body["tools"] = json!(request
                .tools
                .iter()
                .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters }))
                .collect::<Vec<_>>());
            body["tool_choice"] = json!({ "type": "auto" });
        }
        body
    }

    async fn send(&self, body: &Value) -> Result<Value> {
        let response = self
            .http
            .post(self.endpoint())
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .json(body)
            .send()
            .await
            .map_err(|e| {
                if e.is_timeout() {
                    NexusError::timeout(format!("Claude did not answer in time: {e}"))
                } else {
                    NexusError::ai(format!("Could not reach Claude: {e}"))
                }
            })?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| NexusError::ai(format!("Could not read the Claude reply: {e}")))?;
        if !status.is_success() {
            let detail = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(str::to_string))
                .unwrap_or_else(|| text.chars().take(300).collect());
            let code = status.as_u16();
            let hint = match code {
                401 | 403 => " Check the API key.",
                404 => " Check the model name.",
                429 => " Claude is rate limiting requests.",
                529 => " Claude is overloaded; try again in a moment.",
                _ => "",
            };
            return Err(NexusError::ai(format!("Claude returned HTTP {code}: {detail}.{hint}")));
        }
        serde_json::from_str(&text).map_err(|e| NexusError::ai(format!("Claude returned invalid JSON: {e}")))
    }
}

/// Convert an Anthropic Messages response into a [`CompletionResponse`].
pub fn parse_response(value: &Value, fallback_model: &str) -> Result<CompletionResponse> {
    let Some(blocks) = value.get("content").and_then(|c| c.as_array()) else {
        let detail = value
            .pointer("/error/message")
            .and_then(|m| m.as_str())
            .map(|m| format!(" Claude said: {m}"))
            .unwrap_or_default();
        return Err(NexusError::ai(format!("The Claude reply has no content.{detail}")));
    };
    let mut texts: Vec<&str> = Vec::new();
    let mut tool_calls = Vec::new();
    for block in blocks {
        match block.get("type").and_then(|t| t.as_str()) {
            Some("text") => {
                if let Some(t) = block.get("text").and_then(|t| t.as_str()).filter(|t| !t.trim().is_empty()) {
                    texts.push(t);
                }
            }
            Some("tool_use") => {
                let name = block.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
                if !name.is_empty() {
                    tool_calls.push(ToolCall {
                        id: block.get("id").and_then(|i| i.as_str()).unwrap_or("call").to_string(),
                        name,
                        arguments: block.get("input").map(|i| i.to_string()).unwrap_or_else(|| "{}".to_string()),
                    });
                }
            }
            _ => {}
        }
    }
    let finish_reason = value.get("stop_reason").and_then(|s| s.as_str()).map(|s| match s {
        "end_turn" | "stop_sequence" => "stop".to_string(),
        "tool_use" => "tool_calls".to_string(),
        "max_tokens" => "length".to_string(),
        other => other.to_string(),
    });
    Ok(CompletionResponse {
        content: if texts.is_empty() { None } else { Some(texts.join("\n")) },
        tool_calls,
        finish_reason,
        model: value
            .get("model")
            .and_then(|m| m.as_str())
            .map(str::to_string)
            .or_else(|| Some(fallback_model.to_string())),
    })
}

#[async_trait]
impl AiProvider for AnthropicProvider {
    fn name(&self) -> String {
        format!("AI model · {}", self.model)
    }

    fn is_local(&self) -> bool {
        false
    }

    async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let value = self.send(&self.build_body(&request)).await?;
        parse_response(&value, &self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_core::{ChatMessage, ToolSpec};

    fn provider() -> AnthropicProvider {
        AnthropicProvider::new("https://api.anthropic.com/v1/", "sk-test", "claude-sonnet-5-5", 30).unwrap()
    }

    #[test]
    fn rejects_missing_key_model_and_bad_url() {
        assert!(AnthropicProvider::new("https://x/v1", "", "m", 30).is_err());
        assert!(AnthropicProvider::new("https://x/v1", "k", " ", 30).is_err());
        assert!(AnthropicProvider::new("ftp://x/v1", "k", "m", 30).is_err());
        assert_eq!(provider().endpoint(), "https://api.anthropic.com/v1/messages");
    }

    #[test]
    fn maps_system_tools_and_merges_tool_results() {
        let assistant = ChatMessage {
            role: Role::Assistant,
            content: None,
            tool_calls: vec![
                ToolCall { id: "t1".into(), name: "screenshot".into(), arguments: "{}".into() },
                ToolCall { id: "t2".into(), name: "list_files".into(), arguments: "{\"path\":\"x\"}".into() },
            ],
            tool_call_id: None,
        };
        let tool = |id: &str, text: &str| ChatMessage {
            role: Role::Tool,
            content: Some(text.to_string()),
            tool_calls: Vec::new(),
            tool_call_id: Some(id.to_string()),
        };
        let request = CompletionRequest {
            messages: vec![
                ChatMessage::system("You are NEXUS."),
                ChatMessage::user("take a screenshot"),
                assistant,
                tool("t1", "done"),
                tool("t2", ""),
            ],
            tools: vec![ToolSpec::new("screenshot", "Take a screenshot", json!({"type": "object"}))],
            temperature: Some(0.0),
            max_tokens: None,
        };
        let body = provider().build_body(&request);
        assert_eq!(body["system"], "You are NEXUS.");
        assert_eq!(body["max_tokens"], DEFAULT_MAX_TOKENS);
        assert!(body.get("temperature").is_none());
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3, "user, assistant, one merged tool-result message");
        assert_eq!(messages[1]["content"][1]["type"], "tool_use");
        assert_eq!(messages[1]["content"][1]["input"]["path"], "x");
        let results = messages[2]["content"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["tool_use_id"], "t1");
        assert_eq!(results[1]["content"], "(empty)", "empty tool output must not be sent empty");
    }

    #[test]
    fn parses_text_and_tool_use() {
        let reply = json!({
            "model": "claude-sonnet-5-5",
            "stop_reason": "tool_use",
            "content": [
                {"type": "text", "text": "Taking it now."},
                {"type": "tool_use", "id": "toolu_1", "name": "screenshot", "input": {"a": 1}}
            ]
        });
        let r = parse_response(&reply, "fallback").unwrap();
        assert_eq!(r.content.as_deref(), Some("Taking it now."));
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(r.tool_calls[0].id, "toolu_1");
        assert_eq!(r.tool_calls[0].arguments, "{\"a\":1}");
        assert_eq!(r.finish_reason.as_deref(), Some("tool_calls"));
        assert!(parse_response(&json!({"type": "error", "error": {"message": "bad"}}), "m").is_err());
    }
}
