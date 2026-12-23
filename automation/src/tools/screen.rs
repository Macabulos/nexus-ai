//! Screen and vision tools: screenshots, screen reading (UIA + OCR), finding
//! and clicking UI controls, and waiting for screen changes.

use super::{invalid, opt_bool, opt_i64, opt_str, opt_u64, req_str, schema, short, spec};
use async_trait::async_trait;
use nexus_computer::{Mark, Shape};
use nexus_core::{Tool, ToolContext, ToolImage, ToolOutcome, ToolSpec};
use nexus_security::Permission;
use nexus_vision::{ElementQuery, UiElement, VisionService};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

async fn capture(ctx: &ToolContext) -> Result<nexus_core::ScreenImage, ToolOutcome> {
    if let Some(stop) = super::cancelled(ctx) {
        return Err(stop);
    }
    match tokio::task::spawn_blocking(nexus_computer::capture_screen).await {
        Ok(Ok(img)) => Ok(img),
        Ok(Err(e)) => Err(ToolOutcome::failure(format!("Could not capture the screen: {e}"), true)),
        Err(e) => Err(ToolOutcome::failure(format!("Capture task failed: {e}"), true)),
    }
}

pub(crate) fn element_label(e: &UiElement) -> String {
    let name = if e.name.is_empty() { "(no name)" } else { &e.name };
    format!("{} \"{}\" at ({},{})", e.role, short(name, 50), e.center_x, e.center_y)
}

pub(crate) fn query_from_args(args: &Value) -> Result<ElementQuery, String> {
    let name = opt_str(args, "query").or_else(|| opt_str(args, "name"));
    let role = opt_str(args, "role");
    let window_title = opt_str(args, "window");
    let include_text = opt_bool(args, "include_text", false);
    let limit = opt_u64(args, "limit", 30, 1, 100) as usize;
    Ok(ElementQuery {
        name,
        role,
        window_title,
        include_text,
        all: false,
        limit,
    })
}

// ---------------------------------------------------------------------------
// screenshot
// ---------------------------------------------------------------------------

pub struct ScreenshotTool;

#[async_trait]
impl Tool for ScreenshotTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "screenshot",
            "Take a screenshot of the whole screen (all monitors) and show it in NEXUS.",
            schema(json!({}), &[]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::ScreenCapture
    }
    async fn execute(&self, _args: Value, ctx: &ToolContext) -> ToolOutcome {
        let image = match capture(ctx).await {
            Ok(i) => i,
            Err(out) => return out,
        };
        match ToolImage::from_screen(&image) {
            Ok(img) => {
                let summary = format!("Took a screenshot ({}x{} pixels).", image.width, image.height);
                ToolOutcome::verified(summary)
                    .with_data(json!({"width": image.width, "height": image.height}))
                    .with_image(img)
            }
            Err(e) => ToolOutcome::failure(format!("Could not encode the screenshot: {e}"), true),
        }
    }
}

// ---------------------------------------------------------------------------
// read_screen
// ---------------------------------------------------------------------------

pub struct ReadScreenTool {
    pub vision: Arc<VisionService>,
}

#[async_trait]
impl Tool for ReadScreenTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "read_screen",
            "Capture the screen and report what is on it: the active window, open windows, visible UI controls with names, and on-screen text from OCR. Use this to understand the current screen state.",
            schema(
                json!({"include_ocr": {"type": "boolean", "description": "Run OCR on the screenshot (default true)."}}),
                &[],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::ScreenCapture
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let include_ocr = opt_bool(&args, "include_ocr", true);
        let image = match capture(ctx).await {
            Ok(i) => i,
            Err(out) => return out,
        };
        let fg = nexus_computer::foreground_window();
        let windows = nexus_computer::list_windows();

        // UI Automation controls of the active window.
        let mut controls: Vec<UiElement> = Vec::new();
        let mut uia_note = String::new();
        let query = ElementQuery {
            name: None,
            role: None,
            window_title: fg.as_ref().map(|w| w.title.clone()).filter(|t| !t.trim().is_empty()),
            include_text: true,
            all: true,
            limit: 45,
        };
        match self.vision.find(query).await {
            Ok(list) => controls = list,
            Err(e) => uia_note = format!(" UI Automation could not read the window ({e})."),
        }

        // OCR text.
        let mut ocr_text = String::new();
        let mut ocr_note = String::new();
        if include_ocr {
            if self.vision.ocr_available() {
                match self.vision.ocr(image.clone()).await {
                    Ok(result) => ocr_text = result.text,
                    Err(e) => ocr_note = format!(" OCR failed ({e})."),
                }
            } else {
                ocr_note = " Windows OCR is not available on this PC.".to_string();
            }
        }

        let mut lines: Vec<String> = Vec::new();
        match &fg {
            Some(w) => lines.push(format!(
                "Active window: \"{}\" ({}).",
                short(&w.title, 80),
                if w.process_name.is_empty() { "unknown app" } else { &w.process_name }
            )),
            None => lines.push("Active window: unknown.".to_string()),
        }
        if !controls.is_empty() {
            let shown: Vec<String> = controls.iter().take(12).map(element_label).collect();
            lines.push(format!(
                "UI controls ({} found, {} shown): {}.",
                controls.len(),
                shown.len(),
                shown.join("; ")
            ));
        } else if !uia_note.is_empty() {
            lines.push(uia_note.trim().to_string());
        } else {
            lines.push("UI controls: none found.".to_string());
        }
        if include_ocr {
            if ocr_text.trim().is_empty() && ocr_note.is_empty() {
                lines.push("OCR text: none found.".to_string());
            } else if !ocr_text.trim().is_empty() {
                lines.push(format!("OCR text: {}", short(&ocr_text.replace(['\r', '\n'], " | "), 1800)));
            }
            if !ocr_note.is_empty() {
                lines.push(ocr_note.trim().to_string());
            }
        }
        let open_titles: Vec<String> = windows.iter().take(8).map(|w| format!("\"{}\"", short(&w.title, 45))).collect();
        lines.push(format!("Open windows: {}.", open_titles.join(", ")));

        let summary = lines.join("\n");
        let data = json!({
            "active_window": fg,
            "windows": windows,
            "controls": controls,
            "ocr_text": ocr_text,
            "ocr_available": self.vision.ocr_available(),
        });
        let mut outcome = ToolOutcome::verified(summary).with_data(data);
        if let Ok(img) = ToolImage::from_screen(&image) {
            outcome = outcome.with_image(img);
        }
        outcome
    }
}

// ---------------------------------------------------------------------------
// find_elements
// ---------------------------------------------------------------------------

pub struct FindElementsTool {
    pub vision: Arc<VisionService>,
}

#[async_trait]
impl Tool for FindElementsTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "find_elements",
            "Find UI controls (buttons, edit fields, links, tabs, menu items, text) by name or role using Windows UI Automation. With no name, lists the interactive controls on the active window.",
            schema(
                json!({
                    "query": {"type": "string", "description": "Part of the control name or automation id."},
                    "role": {"type": "string", "description": "Optional role: button, edit, hyperlink, checkbox, combobox, menuitem, tabitem, listitem, radiobutton, text."},
                    "window": {"type": "string", "description": "Optional window title part. Defaults to the whole desktop."},
                    "include_text": {"type": "boolean"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 100}
                }),
                &[],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        if let Some(stop) = super::cancelled(ctx) {
            return stop;
        }
        let query = match query_from_args(&args) {
            Ok(q) => q,
            Err(e) => return invalid(e),
        };
        let label = query.name.clone().unwrap_or_default();
        match self.vision.find(query).await {
            Ok(list) if list.is_empty() => {
                let what = if label.is_empty() {
                    "interactive UI controls".to_string()
                } else {
                    format!("UI controls matching \"{}\"", short(&label, 60))
                };
                ToolOutcome::verified(format!("No {what} were found.")).with_data(json!({"elements": []}))
            }
            Ok(list) => {
                let shown: Vec<String> = list.iter().take(10).map(element_label).collect();
                let summary = format!(
                    "Found {} element(s){}: {}{}",
                    list.len(),
                    if label.is_empty() { String::new() } else { format!(" matching \"{}\"", short(&label, 60)) },
                    shown.join("; "),
                    if list.len() > shown.len() { "; …" } else { "." }
                );
                ToolOutcome::verified(summary).with_data(json!({"elements": list}))
            }
            Err(e) => ToolOutcome::failure(format!("Could not read UI controls: {e}"), true),
        }
    }
}

// ---------------------------------------------------------------------------
// click_element
// ---------------------------------------------------------------------------

pub struct ClickElementTool {
    pub vision: Arc<VisionService>,
}

#[async_trait]
impl Tool for ClickElementTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "click_element",
            "Find a UI control by its visible name (or role) with UI Automation and click its centre with the mouse. Re-reads the UI on every attempt, so it survives moved or resized windows.",
            schema(
                json!({
                    "query": {"type": "string", "description": "Visible name of the control, e.g. \"Save\"."},
                    "role": {"type": "string"},
                    "window": {"type": "string"},
                    "index": {"type": "integer", "minimum": 0, "description": "Which match to click when several match (default 0)."}
                }),
                &["query"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        if let Some(stop) = super::cancelled(ctx) {
            return stop;
        }
        let query = match query_from_args(&args) {
            Ok(q) => q,
            Err(e) => return invalid(e),
        };
        let label = query.name.clone().unwrap_or_default();
        if label.is_empty() {
            return invalid("Argument \"query\" is required for click_element.");
        }
        let index = opt_u64(&args, "index", 0, 0, 50) as usize;
        // Before the search: the user may move the window.
        if let Err(stop) = super::Turn::new().wait(ctx, false).await {
            return stop;
        }
        let list = match self.vision.find(query).await {
            Ok(l) => l,
            Err(e) => return ToolOutcome::failure(format!("Could not read UI controls: {e}"), true),
        };
        let Some(el) = list.get(index).cloned() else {
            return ToolOutcome::failure(
                format!("No enabled UI control matches \"{}\".", short(&label, 60)),
                true,
            );
        };
        if !el.enabled {
            return ToolOutcome::failure(format!("The control {} is disabled.", element_label(&el)), true);
        }
        let (x, y) = (el.center_x, el.center_y);
        match super::click_at(ctx, (x, y), nexus_computer::MouseButton::Left, false).await {
            Ok(()) => ToolOutcome::success(format!(
                "Clicked {} — NEXUS cannot confirm the result of a raw click; check the next step or the screenshot.",
                element_label(&el)
            ))
            .with_data(json!({"element": el})),
            Err(stop) => stop,
        }
    }
}

// ---------------------------------------------------------------------------
// draw_on_screen
// ---------------------------------------------------------------------------

pub struct DrawTool {
    pub vision: Arc<VisionService>,
}

#[async_trait]
impl Tool for DrawTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "draw_on_screen",
            "Draw above all windows to show the user something: a circle, box or arrow at a UI control (target) or at screen coordinates, or a text. Clicks go through the drawing, and it disappears by itself.",
            schema(
                json!({
                    "shape": {"type": "string", "enum": ["circle", "box", "arrow", "text"]},
                    "target": {"type": "string", "description": "Visible name of the control to mark, e.g. \"Save\"."},
                    "text": {"type": "string", "description": "Label at the shape, or the text to show."},
                    "x": {"type": "integer"},
                    "y": {"type": "integer"},
                    "width": {"type": "integer"},
                    "height": {"type": "integer"},
                    "seconds": {"type": "integer", "minimum": 1, "maximum": 60},
                    "clear": {"type": "boolean", "description": "Remove all drawings instead."}
                }),
                &[],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        if let Some(stop) = super::cancelled(ctx) {
            return stop;
        }
        if opt_bool(&args, "clear", false) {
            nexus_computer::clear_drawings();
            return ToolOutcome::success("Removed the drawings from the screen.");
        }
        let name = opt_str(&args, "shape").unwrap_or_else(|| "circle".to_string()).to_lowercase();
        let shape = match name.as_str() {
            "circle" => Shape::Circle,
            "box" => Shape::Box,
            "arrow" => Shape::Arrow,
            "text" => Shape::Text,
            other => return invalid(format!("Unknown shape \"{other}\". Use circle, box, arrow or text.")),
        };
        let text = short(&opt_str(&args, "text").unwrap_or_default(), 300);
        if shape == Shape::Text && text.is_empty() {
            return invalid("Argument \"text\" is required to show a text.");
        }
        let number = |key: &str| opt_i64(&args, key).map(|v| v.clamp(-100_000, 100_000) as i32);
        let mut place = "on the screen".to_string();
        let (x, y, width, height) = if let Some(target) = opt_str(&args, "target") {
            let query = ElementQuery { include_text: true, ..ElementQuery::by_name(&target) };
            let found = match self.vision.find(query).await {
                Ok(list) => list.into_iter().find(|e| e.width > 0 && e.height > 0),
                Err(e) => return ToolOutcome::failure(format!("Could not read UI controls: {e}"), true),
            };
            let Some(el) = found else {
                return ToolOutcome::failure(format!("Nothing on the screen is called \"{}\".", short(&target, 60)), true);
            };
            place = format!("at {}", element_label(&el));
            (el.x, el.y, el.width, el.height)
        } else if let (Some(x), Some(y)) = (number("x"), number("y")) {
            (x, y, number("width").unwrap_or(80).max(1), number("height").unwrap_or(80).max(1))
        } else {
            match nexus_computer::virtual_screen_rect() {
                Ok((x, y, w, h)) => (x + w / 2 - 120, y + h / 2 - 90, 240, 180),
                Err(e) => return ToolOutcome::failure(e.to_string(), false),
            }
        };
        let seconds = opt_u64(&args, "seconds", 8, 1, 60);
        match nexus_computer::draw(Mark { shape, x, y, width, height, text }, Duration::from_secs(seconds)) {
            Ok(()) => ToolOutcome::success(format!("Drew a {name} {place} for {seconds} seconds.")),
            Err(e) => ToolOutcome::failure(e.to_string(), false),
        }
    }
}

// ---------------------------------------------------------------------------
// set_element_text
// ---------------------------------------------------------------------------

pub struct SetElementTextTool {
    pub vision: Arc<VisionService>,
}

#[async_trait]
impl Tool for SetElementTextTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "set_element_text",
            "Set the text of an edit field through UI Automation (no keyboard focus needed) and verify the value.",
            schema(
                json!({
                    "query": {"type": "string", "description": "Name or automation id of the edit field."},
                    "text": {"type": "string"},
                    "window": {"type": "string"}
                }),
                &["query", "text"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::InputControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        if let Some(stop) = super::cancelled(ctx) {
            return stop;
        }
        let query = match query_from_args(&args) {
            Ok(q) => q,
            Err(e) => return invalid(e),
        };
        let text = match req_str(&args, "text") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let label = query.name.clone().unwrap_or_else(|| "text".to_string());
        match self.vision.set_element_text(query, text.clone()).await {
            Ok(el) => ToolOutcome::verified(format!(
                "Set the text of {} to \"{}\" and read it back.",
                element_label(&el),
                short(&text, 60)
            ))
            .with_data(json!({"element": el})),
            Err(nexus_vision::VisionError::NotFound(m)) => ToolOutcome::failure(m, true),
            Err(e) => ToolOutcome::failure(format!("Could not set \"{}\": {e}", short(&label, 50)), false),
        }
    }
}

// ---------------------------------------------------------------------------
// wait_for_screen_change
// ---------------------------------------------------------------------------

pub struct WaitForScreenChangeTool {
    pub vision: Arc<VisionService>,
}

#[async_trait]
impl Tool for WaitForScreenChangeTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "wait_for_screen_change",
            "Watch the screen and wait until it changes (for example after a page loads or a dialog opens), or until the timeout passes.",
            schema(
                json!({
                    "timeout_ms": {"type": "integer", "minimum": 500, "maximum": 60000},
                    "threshold": {"type": "number", "minimum": 0.001, "maximum": 1.0, "description": "Share of changed pixels that counts as a change (default 0.01)."}
                }),
                &[],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::ScreenCapture
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let timeout_ms = opt_u64(&args, "timeout_ms", 10_000, 500, 60_000);
        let threshold = super::opt_f64(&args, "threshold", 0.01, 0.001, 1.0) as f32;
        let result = self
            .vision
            .wait_for_change(std::time::Duration::from_millis(timeout_ms), threshold, std::time::Duration::from_millis(250))
            .await;
        match result {
            Ok((diff, image)) => {
                let img = ToolImage::from_screen(&image).ok();
                let outcome = if diff.changed(threshold) {
                    let region = diff
                        .changed_region
                        .as_ref()
                        .map(|r| format!(" in the area ({}, {}) {}x{}", r.x, r.y, r.width, r.height))
                        .unwrap_or_default();
                    ToolOutcome::verified(format!(
                        "The screen changed: {:.1}% of pixels differ{}.",
                        diff.changed_ratio * 100.0,
                        region
                    ))
                } else {
                    ToolOutcome::verified(format!("The screen did not change within {:.1} seconds.", timeout_ms as f64 / 1000.0))
                };
                let outcome = outcome.with_data(json!({"diff": diff}));
                match img {
                    Some(i) => outcome.with_image(i),
                    None => outcome,
                }
            }
            Err(e) => ToolOutcome::failure(format!("Could not watch the screen: {e}"), true),
        }
    }
}
