//! Minimal Chrome DevTools Protocol client: JSON-RPC over one WebSocket.

use crate::{BrowserError, BResult};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

pub struct CdpClient {
    stream: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    pub session_id: Option<String>,
}

impl CdpClient {
    pub async fn connect(ws_url: &str) -> BResult<Self> {
        let (stream, _) = timeout(Duration::from_secs(10), connect_async(ws_url))
            .await
            .map_err(|_| BrowserError::Cdp("Timed out connecting to the browser.".to_string()))?
            .map_err(|e| BrowserError::Cdp(format!("Could not connect to the browser: {e}")))?;
        Ok(Self {
            stream,
            next_id: 1,
            session_id: None,
        })
    }

    /// Send one command and wait for the response with the same id. Events
    /// and responses to other commands are skipped.
    pub async fn send(&mut self, method: &str, params: Value) -> BResult<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = &self.session_id {
            message["sessionId"] = json!(session);
        }
        self.stream
            .send(Message::Text(message.to_string().into()))
            .await
            .map_err(|e| BrowserError::Cdp(format!("Could not send \"{method}\" to the browser: {e}")))?;

        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(BrowserError::Cdp(format!("The browser did not answer \"{method}\" in time.")));
            }
            let next = match timeout(remaining, self.stream.next()).await {
                Ok(Some(frame)) => frame,
                Ok(None) => return Err(BrowserError::Cdp("The browser closed the connection.".to_string())),
                Err(_) => {
                    return Err(BrowserError::Cdp(format!(
                        "The browser did not answer \"{method}\" in time."
                    )))
                }
            };
            let frame = next.map_err(|e| BrowserError::Cdp(format!("Browser connection error: {e}")))?;
            let text = match frame {
                Message::Text(t) => t.to_string(),
                Message::Binary(b) => String::from_utf8_lossy(&b).to_string(),
                Message::Ping(payload) => {
                    let _ = self.stream.send(Message::Pong(payload)).await;
                    continue;
                }
                Message::Close(_) => {
                    return Err(BrowserError::Cdp("The browser closed the connection.".to_string()))
                }
                _ => continue,
            };
            let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
            if value.get("id").and_then(|v| v.as_u64()) != Some(id) {
                continue;
            }
            if let Some(error) = value.get("error") {
                let message = error
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("unknown error");
                return Err(BrowserError::Cdp(format!("\"{method}\" failed: {message}")));
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Run JavaScript in the page and return the JSON value of the result.
    pub async fn evaluate(&mut self, expression: &str) -> BResult<Value> {
        let result = self
            .send(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true,
                    "userGesture": true,
                }),
            )
            .await?;
        if let Some(exception) = result.get("exceptionDetails") {
            let message = exception
                .pointer("/exception/description")
                .and_then(|v| v.as_str())
                .or_else(|| exception.get("text").and_then(|v| v.as_str()))
                .unwrap_or("script error");
            return Err(BrowserError::Script(message.to_string()));
        }
        Ok(result.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }
}
