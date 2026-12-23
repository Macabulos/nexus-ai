use nexus_ai::presets::{build_provider, mask_key, presets};
use nexus_ai::{parse_completion, OpenAiCompatProvider, ProviderSettings};
use nexus_core::{AiProvider, ChatMessage, CompletionRequest, ToolCall, ToolSpec};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Start a tiny HTTP server that answers the next `replies.len()` connections
/// with the given status codes and bodies and records each request.
async fn n_shot_server(replies: Vec<(u16, String)>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for (status, body) in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 65536];
            let mut data = Vec::new();
            // Read headers, then the body based on Content-Length.
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&buf[..n]);
                if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&data[..pos]).to_lowercase();
                    let len: usize = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    if data.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
            requests.push(String::from_utf8_lossy(&data).to_string());
            let reason = if status == 200 { "OK" } else { "Bad Request" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.ok();
        }
        requests
    });
    (format!("http://{addr}/v1"), handle)
}

/// One-shot variant that returns the single request it got.
async fn one_shot_server(status: u16, body: String) -> (String, tokio::task::JoinHandle<String>) {
    let (base, handle) = n_shot_server(vec![(status, body)]).await;
    let mapped = tokio::spawn(async move { handle.await.unwrap().into_iter().next().unwrap() });
    (base, mapped)
}

#[tokio::test]
async fn complete_parses_content_and_sends_expected_request() {
    let body = json!({
        "id": "x",
        "model": "test-model",
        "choices": [{ "message": { "role": "assistant", "content": "  hello from model  " }, "finish_reason": "stop" }]
    })
    .to_string();
    let (base, server) = one_shot_server(200, body).await;
    let provider = OpenAiCompatProvider::new(&base, Some("sk-test-key"), "test-model", false, 10, true).unwrap();
    let resp = provider
        .complete(CompletionRequest {
            messages: vec![ChatMessage::system("be brief"), ChatMessage::user("hi")],
            tools: vec![ToolSpec::new(
                "click",
                "Click the mouse",
                json!({"type": "object", "properties": {"x": {"type": "integer"}}}),
            )],
            temperature: Some(0.2),
            max_tokens: Some(64),
        })
        .await
        .unwrap();
    assert_eq!(resp.content.as_deref(), Some("  hello from model  "));
    assert_eq!(resp.finish_reason.as_deref(), Some("stop"));
    assert_eq!(resp.model.as_deref(), Some("test-model"));
    assert!(resp.tool_calls.is_empty());

    let request = server.await.unwrap();
    assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1"), "{request}");
    assert!(request.to_lowercase().contains("authorization: bearer sk-test-key"));
    let json_body: serde_json::Value =
        serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(json_body["model"], "test-model");
    assert_eq!(json_body["messages"][0]["role"], "system");
    assert_eq!(json_body["messages"][1]["content"], "hi");
    assert_eq!(json_body["tools"][0]["function"]["name"], "click");
    assert_eq!(json_body["tool_choice"], "auto");
    assert_eq!(json_body["stream"], false);
}

#[tokio::test]
async fn complete_parses_tool_calls_and_omits_response_format_with_tools() {
    let body = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": { "name": "click", "arguments": "{\"x\":5}" }
                }]
            },
            "finish_reason": "tool_calls"
        }]
    })
    .to_string();
    let (base, server) = one_shot_server(200, body).await;
    let provider = OpenAiCompatProvider::new(&base, None, "m", true, 10, true).unwrap();
    let resp = provider
        .complete(CompletionRequest {
            messages: vec![ChatMessage::assistant("calling")],
            tools: vec![ToolSpec::new("click", "Click", json!({}))],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        resp.tool_calls,
        vec![ToolCall {
            id: "call_1".into(),
            name: "click".into(),
            arguments: "{\"x\":5}".into()
        }]
    );
    assert!(resp.content.is_none());
    let request = server.await.unwrap();
    let json_body: serde_json::Value =
        serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert!(json_body.get("response_format").is_none());
    assert!(!request.to_lowercase().contains("authorization"));
}

#[tokio::test]
async fn json_mode_retries_without_response_format_on_http_400() {
    // First reply rejects response_format, second accepts a plain request.
    let (base, server) = n_shot_server(vec![
        (
            400,
            json!({"error": {"message": "response_format is not supported"}}).to_string(),
        ),
        (
            200,
            json!({"choices": [{"message": {"content": "{\"ok\":true}"}}]}).to_string(),
        ),
    ])
    .await;
    let provider = OpenAiCompatProvider::new(&base, None, "m", true, 10, true).unwrap();
    let resp = provider
        .complete(CompletionRequest {
            messages: vec![ChatMessage::user("plan")],
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(resp.content.as_deref(), Some("{\"ok\":true}"));
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].contains("response_format"));
    assert!(!requests[1].contains("response_format"));
}

#[tokio::test]
async fn http_errors_become_readable_messages() {
    let (base, server) = one_shot_server(401, json!({"error": {"message": "Incorrect API key"}}).to_string()).await;
    let provider = OpenAiCompatProvider::new(&base, Some("bad"), "m", false, 10, false).unwrap();
    let err = provider
        .complete(CompletionRequest {
            messages: vec![ChatMessage::user("hi")],
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert!(err.message.contains("HTTP 401"), "{}", err.message);
    assert!(err.message.contains("Incorrect API key"), "{}", err.message);
    assert!(err.message.contains("API key"), "{}", err.message);
    server.await.unwrap();
}

#[tokio::test]
async fn unreachable_provider_returns_ai_error() {
    // Bind then drop to get a port that refuses connections.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let provider = OpenAiCompatProvider::new(&format!("http://{addr}/v1"), None, "m", false, 5, true).unwrap();
    let err = provider
        .complete(CompletionRequest {
            messages: vec![ChatMessage::user("hi")],
            ..Default::default()
        })
        .await
        .unwrap_err();
    assert!(err.message.contains("Could not reach"), "{}", err.message);
}

#[test]
fn parse_completion_handles_content_arrays_and_missing_choices() {
    let value = json!({
        "choices": [{"message": {"content": [{"type": "text", "text": "part one"}, {"type": "text", "text": "part two"}]}}]
    });
    let resp = parse_completion(&value, "m").unwrap();
    assert_eq!(resp.content.as_deref(), Some("part one\npart two"));

    let bad = json!({"error": {"message": "model not found"}});
    let err = parse_completion(&bad, "m").unwrap_err();
    assert!(err.message.contains("model not found"));

    let empty = json!({"choices": []});
    assert!(parse_completion(&empty, "m").is_err());
}

#[test]
fn presets_include_offline_and_local_and_remote_options() {
    let all = presets();
    assert!(all.iter().any(|p| p.id == "offline"));
    assert!(all.iter().any(|p| p.id == "lmstudio" && p.local));
    assert!(all.iter().any(|p| p.id == "ollama" && p.local && !p.needs_key));
    assert!(all.iter().any(|p| p.id == "qwen" && p.local && !p.needs_key));
    assert!(all.iter().any(|p| p.id == "openai" && !p.local && p.needs_key));
    // Every non-offline preset has a URL except the custom one.
    for p in all {
        if p.id != "custom" && p.id != "offline" {
            assert!(!p.base_url.is_empty(), "{} needs a default URL", p.id);
        }
    }
}

fn expect_err(settings: &ProviderSettings) -> String {
    match build_provider(settings) {
        Ok(_) => panic!("expected a settings error"),
        Err(e) => e.message,
    }
}

#[test]
fn build_provider_validates_settings() {
    // Offline preset -> no provider.
    let offline = ProviderSettings::default();
    assert!(matches!(build_provider(&offline), Ok(None)));

    // Local preset fills the default URL; a missing model is still an error.
    let mut s = ProviderSettings {
        preset: "ollama".into(),
        ..Default::default()
    };
    let resolved = s.resolved();
    assert_eq!(resolved.base_url, "http://127.0.0.1:11434/v1");
    assert_eq!(resolved.model, "qwen2.5:7b");
    // A blank model falls back to the preset default.
    s.model = " ".into();
    assert!(matches!(build_provider(&s), Ok(Some(_))));
    // Custom preset without a model is an error.
    let s = ProviderSettings {
        preset: "custom".into(),
        base_url: "http://127.0.0.1:9999/v1".into(),
        model: " ".into(),
        ..Default::default()
    };
    let err = expect_err(&s);
    assert!(err.contains("model name"), "{err}");

    // Remote preset without key is rejected.
    let remote = ProviderSettings {
        preset: "openai".into(),
        ..Default::default()
    };
    let err = expect_err(&remote);
    assert!(err.contains("API key"), "{err}");

    // Complete remote settings build a provider.
    let remote = ProviderSettings {
        preset: "openai".into(),
        api_key: Some("sk-123".into()),
        ..Default::default()
    };
    let provider = match build_provider(&remote) {
        Ok(Some(p)) => p,
        other => panic!("expected a provider, got ok={}", other.is_ok()),
    };
    assert!(!provider.is_local());
    assert!(provider.name().contains("gpt-4o-mini"));

    // Bad URL scheme is rejected.
    let bad = ProviderSettings {
        preset: "custom".into(),
        base_url: "ftp://example.com".into(),
        model: "m".into(),
        ..Default::default()
    };
    assert!(build_provider(&bad).is_err());
}

#[test]
fn mask_key_hides_the_secret() {
    assert_eq!(mask_key(""), "");
    assert_eq!(mask_key("short"), "••••••••");
    let masked = mask_key("sk-1234567890abcdef");
    assert!(masked.starts_with("sk-"));
    assert!(masked.ends_with("cdef"));
    assert!(!masked.contains("567890"));
}

#[tokio::test]
async fn claude_preset_uses_native_messages_api_with_key_and_version_headers() {
    let reply = json!({
        "model": "claude-sonnet-5-5",
        "stop_reason": "tool_use",
        "content": [
            {"type": "text", "text": "On it."},
            {"type": "tool_use", "id": "toolu_9", "name": "click", "input": {"x": 5}}
        ]
    })
    .to_string();
    let (base, server) = one_shot_server(200, reply).await;
    // The real preset is used; only the URL is redirected to the local stub.
    let settings = ProviderSettings {
        preset: "anthropic".to_string(),
        base_url: base,
        api_key: Some("sk-ant-test".to_string()),
        ..ProviderSettings::default()
    };
    let provider = build_provider(&settings).unwrap().expect("a provider");
    assert!(!provider.is_local());
    let resp = provider
        .complete(CompletionRequest {
            messages: vec![ChatMessage::system("be brief"), ChatMessage::user("click it")],
            tools: vec![ToolSpec::new("click", "Click the mouse", json!({"type": "object"}))],
            temperature: Some(0.0),
            max_tokens: Some(64),
        })
        .await
        .unwrap();
    assert_eq!(resp.content.as_deref(), Some("On it."));
    assert_eq!(resp.tool_calls.len(), 1);
    assert_eq!(resp.tool_calls[0].name, "click");

    let request = server.await.unwrap();
    let lower = request.to_lowercase();
    assert!(request.starts_with("POST /v1/messages HTTP/1.1"), "{request}");
    assert!(lower.contains("x-api-key: sk-ant-test"));
    assert!(lower.contains("anthropic-version: 2023-06-01"));
    assert!(!lower.contains("authorization:"), "Claude must not get a bearer header");
    let body: serde_json::Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["model"], "claude-sonnet-5-5");
    assert_eq!(body["system"], "be brief");
    assert_eq!(body["tools"][0]["name"], "click");
}

#[test]
fn claude_and_other_online_presets_need_a_key() {
    for id in ["anthropic", "gemini", "mistral", "deepseek", "xai", "together"] {
        let p = nexus_ai::preset(id).unwrap_or_else(|| panic!("missing preset {id}"));
        assert!(p.needs_key && !p.local, "{id}");
    }
    let no_key = ProviderSettings { preset: "anthropic".to_string(), ..ProviderSettings::default() };
    assert!(build_provider(&no_key).is_err());
}
