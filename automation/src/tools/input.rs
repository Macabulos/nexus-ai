//! Mouse and keyboard tools.

use super::{invalid, opt_bool, opt_i64, opt_str, opt_u64, req_str, schema, short, spec, Deps, Turn};
use async_trait::async_trait;
use nexus_core::{Tool, ToolContext, ToolOutcome, ToolSpec};
use nexus_security::Permission;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// click (raw coordinates)
// ---------------------------------------------------------------------------

pub struct ClickTool;

#[async_trait]
impl Tool for ClickTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "click",
            "Click the mouse at screen coordinates (x, y). Prefer click_element with a control name when possible.",
            schema(
                json!({
                    "x": {"type": "integer"},
                    "y": {"type": "integer"},
                    "button": {"type": "string", "enum": ["left", "right", "middle"]},
                    "double": {"type": "boolean"}
                }),
                &["x", "y"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let (Some(x), Some(y)) = (opt_i64(&args, "x"), opt_i64(&args, "y")) else {
            return invalid("Arguments \"x\" and \"y\" are required (screen pixels).");
        };
        let button = match opt_str(&args, "button").unwrap_or_else(|| "left".to_string()).to_lowercase().as_str() {
            "left" => nexus_computer::MouseButton::Left,
            "right" => nexus_computer::MouseButton::Right,
            "middle" => nexus_computer::MouseButton::Middle,
            other => return invalid(format!("Unknown mouse button \"{other}\". Use left, right or middle.")),
        };
        let double = opt_bool(&args, "double", false);
        let (x, y) = (x as i32, y as i32);
        match super::click_at(ctx, (x, y), button, double).await {
            Ok(()) => ToolOutcome::success(format!(
                "{} at ({x}, {y}). NEXUS cannot confirm what a raw click did; check the screen or the next step.",
                if double { "Double-clicked" } else { "Clicked" }
            ))
            .with_data(json!({"x": x, "y": y, "double": double})),
            Err(stop) => stop,
        }
    }
}

// ---------------------------------------------------------------------------
// type_text
// ---------------------------------------------------------------------------

pub struct TypeTextTool {
    pub vision: Arc<nexus_vision::VisionService>,
}

#[async_trait]
impl Tool for TypeTextTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "type_text",
            "Type text into the app that has keyboard focus, using Unicode key events. Works with any keyboard layout. NEXUS tries to verify the text with UI Automation.",
            schema(json!({"text": {"type": "string", "description": "Text to type."}}), &["text"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let text = match req_str(&args, "text") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        if text.chars().count() > 4000 {
            return invalid("The text is too long to type at once (4000 characters at most).");
        }
        let before = self.vision.focused_value().await;
        // In short pieces, so the user can take over or stop in the middle of a long text.
        let turn = Turn::new();
        let mut result = Ok(Ok(()));
        for piece in text.chars().collect::<Vec<_>>().chunks(4) {
            if let Err(stop) = turn.wait(ctx, true).await.and_then(|_| turn.check_window()) {
                return stop;
            }
            let piece: String = piece.iter().collect();
            result = tokio::task::spawn_blocking(move || nexus_computer::type_text(&piece)).await;
            if !matches!(result, Ok(Ok(()))) {
                break;
            }
        }
        if let Some(stop) = super::cancelled(ctx) {
            return stop;
        }
        match result {
            Ok(Ok(())) => {
                tokio::time::sleep(Duration::from_millis(180)).await;
                let after = self.vision.focused_value().await;
                let verified = match (&before, &after) {
                    (Some(b), Some(a)) => a != b && (a.contains(&text) || a.trim_end() == text.trim_end()),
                    _ => false,
                };
                let count = text.chars().count();
                if verified {
                    ToolOutcome::verified(format!("Typed {count} characters and confirmed them in the focused field."))
                        .with_data(json!({"characters": count, "verified": true}))
                } else {
                    ToolOutcome::success(format!(
                        "Typed {count} characters into the focused app. NEXUS could not confirm the text (the target may not be a standard text field)."
                    ))
                    .with_data(json!({"characters": count, "verified": false}))
                }
            }
            Ok(Err(e)) => ToolOutcome::failure(e.to_string(), true),
            Err(e) => ToolOutcome::failure(format!("Typing task failed: {e}"), true),
        }
    }
}

// ---------------------------------------------------------------------------
// press_keys
// ---------------------------------------------------------------------------

pub struct PressKeysTool;

#[async_trait]
impl Tool for PressKeysTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "press_keys",
            "Press a key or shortcut such as \"enter\", \"tab\", \"esc\", \"ctrl+s\", \"ctrl+shift+t\", \"alt+f4\" or \"f5\". Accepts one string or an array of combos pressed in order. The Windows key is not allowed.",
            schema(
                json!({"keys": {"oneOf": [{"type": "string"}, {"type": "array", "items": {"type": "string"}}]}}),
                &["keys"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let combos: Vec<String> = match args.get("keys") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(items)) => items.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
            _ => return invalid("Argument \"keys\" is required (a string or an array of strings)."),
        };
        let combos: Vec<String> = combos.into_iter().filter(|c| !c.trim().is_empty()).collect();
        if combos.is_empty() {
            return invalid("Argument \"keys\" is empty.");
        }
        if combos.len() > 12 {
            return invalid("Too many key presses at once (12 at most).");
        }
        let shown = combos.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
        let turn = Turn::new();
        for combo in &combos {
            if let Err(stop) = turn.wait(ctx, true).await {
                return stop;
            }
            let c = combo.clone();
            match tokio::task::spawn_blocking(move || nexus_computer::press_keys(&c)).await {
                Ok(Ok(())) => tokio::time::sleep(Duration::from_millis(90)).await,
                Ok(Err(e)) => return ToolOutcome::failure(e.to_string(), false),
                Err(e) => return ToolOutcome::failure(format!("Key task failed: {e}"), true),
            }
        }
        ToolOutcome::success(format!(
            "Pressed {shown}. NEXUS cannot confirm what a key press changed; check the screen or the next step."
        ))
        .with_data(json!({"keys": combos}))
    }
}

// ---------------------------------------------------------------------------
// scroll
// ---------------------------------------------------------------------------

pub struct ScrollTool;

#[async_trait]
impl Tool for ScrollTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "scroll",
            "Scroll the mouse wheel up or down at the current pointer position (or at x, y when given).",
            schema(
                json!({
                    "direction": {"type": "string", "enum": ["up", "down"]},
                    "amount": {"type": "integer", "minimum": 1, "maximum": 50, "description": "Wheel notches (default 3)."},
                    "x": {"type": "integer"},
                    "y": {"type": "integer"}
                }),
                &["direction"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let direction = match req_str(&args, "direction") {
            Ok(v) => v.to_lowercase(),
            Err(e) => return invalid(e),
        };
        let dir = match direction.as_str() {
            "up" => nexus_computer::ScrollDirection::Up,
            "down" => nexus_computer::ScrollDirection::Down,
            other => return invalid(format!("Unknown scroll direction \"{other}\". Use \"up\" or \"down\".")),
        };
        let amount = opt_u64(&args, "amount", 3, 1, 50) as u32;
        let x = opt_i64(&args, "x").map(|v| v as i32);
        let y = opt_i64(&args, "y").map(|v| v as i32);
        if let Err(stop) = Turn::new().wait(ctx, false).await {
            return stop;
        }
        match tokio::task::spawn_blocking(move || nexus_computer::scroll(x, y, dir, amount)).await {
            Ok(Ok(())) => ToolOutcome::success(format!(
                "Scrolled {} {amount} notch(es). NEXUS cannot confirm the scroll result; take a screenshot if unsure.",
                direction
            ))
            .with_data(json!({"direction": direction, "amount": amount})),
            Ok(Err(e)) => ToolOutcome::failure(e.to_string(), true),
            Err(e) => ToolOutcome::failure(format!("Scroll task failed: {e}"), true),
        }
    }
}

#[allow(dead_code)]
fn _keep_deps(_d: &Deps, _s: &str) -> String {
    short(_s, 10)
}
