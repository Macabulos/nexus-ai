//! Browser tools backed by the NEXUS browser session (Chrome DevTools Protocol).

use super::{browser_failure, invalid, opt_bool, opt_str, opt_u64, req_str, schema, short, spec};
use async_trait::async_trait;
use nexus_browser::BrowserError;
use nexus_core::{ConfirmRequest, Tool, ToolContext, ToolOutcome, ToolSpec};
use nexus_security::{Gate, Permission};
use serde_json::{json, Value};
use std::sync::Arc;

use super::Deps;

// ---------------------------------------------------------------------------
// browser_open
// ---------------------------------------------------------------------------

pub struct BrowserOpenTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserOpenTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_open",
            "Open an http/https URL in the NEXUS browser (Chrome/Edge with its own profile). Starts the browser if needed and verifies the page title.",
            schema(json!({"url": {"type": "string"}}), &["url"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "url") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let url = match ctx.security.check_url(&raw) {
            Ok(u) => u,
            Err(e) => return invalid(e),
        };
        match self.deps.browser.open(&url, None, false).await {
            Ok(info) => ToolOutcome::verified(format!(
                "Opened {}. Page title: \"{}\".",
                short(&info.url, 120),
                if info.title.is_empty() { "(no title)" } else { &info.title }
            ))
            .with_data(json!({"url": info.url, "title": info.title})),
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_search
// ---------------------------------------------------------------------------

pub struct BrowserSearchTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserSearchTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_search",
            "Search the web in the NEXUS browser and return the top results (title, URL, snippet). Engines: duckduckgo (default), bing, google, brave.",
            schema(
                json!({
                    "query": {"type": "string"},
                    "engine": {"type": "string", "enum": ["duckduckgo", "bing", "google", "brave"]}
                }),
                &["query"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let query = match req_str(&args, "query") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let engine = opt_str(&args, "engine");
        if let Some(e) = &engine {
            let normalized = match e.to_lowercase().as_str() {
                "duckduckgo" => "duckduckgo",
                "bing" => "bing",
                "google" => "google",
                "brave" => "brave",
                other => return invalid(format!("Unknown search engine \"{other}\". Use duckduckgo, bing, google or brave.")),
            };
            let _ = normalized;
        }
        // Respect domain restrictions for the search engine page itself.
        if ctx.security.domain_restricted() {
            let url = nexus_browser::search_url(engine.as_deref().unwrap_or("duckduckgo"), &query).unwrap_or_default();
            if let Err(e) = ctx.security.check_url(&url) {
                return ToolOutcome::failure(
                    format!("The browser domain allowlist blocks this search engine. {e}"),
                    false,
                );
            }
        }
        match self.deps.browser.search(&query, engine.as_deref(), None).await {
            Ok(outcome) => {
                if outcome.results.is_empty() {
                    return ToolOutcome::failure(
                        format!(
                            "The search on {} returned no readable results. The search page may have changed or needs a captcha.",
                            outcome.engine
                        ),
                        true,
                    );
                }
                let lines: Vec<String> = outcome
                    .results
                    .iter()
                    .take(5)
                    .enumerate()
                    .map(|(i, r)| {
                        let mut line = format!("{}. {} — {}", i + 1, short(&r.title, 90), short(&r.url, 100));
                        if !r.snippet.is_empty() {
                            line.push_str(&format!(" — {}", short(&r.snippet, 160)));
                        }
                        line
                    })
                    .collect();
                ToolOutcome::verified(format!(
                    "Top results from {} for \"{}\":\n{}",
                    outcome.engine,
                    short(&query, 80),
                    lines.join("\n")
                ))
                .with_data(json!({"engine": outcome.engine, "url": outcome.url, "results": outcome.results}))
            }
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_read
// ---------------------------------------------------------------------------

pub struct BrowserReadTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserReadTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_read",
            "Read the visible text of the current page in the NEXUS browser.",
            schema(json!({"max_chars": {"type": "integer", "minimum": 200, "maximum": 30000}}), &[]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let max_chars = opt_u64(&args, "max_chars", 6000, 200, 30_000) as usize;
        match self.deps.browser.read_text(max_chars).await {
            Ok(page) => {
                if page.text.trim().is_empty() {
                    return ToolOutcome::success(format!(
                        "The page \"{}\" has no visible text (it may still be loading; try browser_wait).",
                        short(&page.title, 80)
                    ))
                    .with_data(json!({"url": page.url, "title": page.title, "text": ""}));
                }
                let summary = format!(
                    "Page \"{}\" ({}):\n{}\n{}",
                    short(&page.title, 90),
                    short(&page.url, 120),
                    short(&page.text, 1800),
                    if page.truncated || page.text.chars().count() > 1800 { "[text shortened; the full text is saved in the task details]" } else { "" }
                );
                ToolOutcome::verified(summary)
                    .with_data(json!({"url": page.url, "title": page.title, "text": page.text, "truncated": page.truncated}))
            }
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_links
// ---------------------------------------------------------------------------

pub struct BrowserLinksTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserLinksTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_links",
            "List the visible links (text and URL) on the current page.",
            schema(json!({"limit": {"type": "integer", "minimum": 1, "maximum": 100}}), &[]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let limit = opt_u64(&args, "limit", 20, 1, 100) as usize;
        match self.deps.browser.links(limit).await {
            Ok(links) if links.is_empty() => {
                ToolOutcome::verified("The page has no visible links.").with_data(json!({"links": []}))
            }
            Ok(links) => {
                let lines: Vec<String> = links
                    .iter()
                    .take(15)
                    .map(|l| format!("- {} — {}", short(&l.text, 70), short(&l.url, 110)))
                    .collect();
                ToolOutcome::verified(format!("{} link(s) on the page:\n{}", links.len(), lines.join("\n")))
                    .with_data(json!({"links": links}))
            }
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_click
// ---------------------------------------------------------------------------

pub struct BrowserClickTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserClickTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_click",
            "Click an element on the current page, found by CSS selector and/or its visible text (link or button label). Uses real mouse events at the element centre.",
            schema(
                json!({
                    "selector": {"type": "string", "description": "CSS selector, e.g. \"#submit\" or \"a[href='/docs']\"."},
                    "text": {"type": "string", "description": "Visible text of a link or button."}
                }),
                &[],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let selector = opt_str(&args, "selector");
        let text = opt_str(&args, "text");
        if selector.is_none() && text.is_none() {
            return invalid("Give a CSS \"selector\" or the visible \"text\" of the element to click.");
        }
        match self.deps.browser.click(selector.as_deref(), text.as_deref()).await {
            Ok(outcome) => ToolOutcome::success(format!(
                "Clicked {} (at {:.0}, {:.0}). NEXUS cannot confirm what the click did; use browser_wait or browser_read to check the page.",
                short(&outcome.description, 80),
                outcome.x,
                outcome.y
            ))
            .with_data(json!({"description": outcome.description, "x": outcome.x, "y": outcome.y})),
            Err(BrowserError::NotFound(m)) => ToolOutcome::failure(m, true),
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_type
// ---------------------------------------------------------------------------

pub struct BrowserTypeTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserTypeTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_type",
            "Type text into a form field on the current page (optionally clearing it first). NEXUS reads the value back to verify it. With submit=true it presses Enter, which needs user confirmation.",
            schema(
                json!({
                    "selector": {"type": "string", "description": "CSS selector of the field. Defaults to the focused field."},
                    "text": {"type": "string"},
                    "clear": {"type": "boolean", "description": "Replace the current value (default true)."},
                    "submit": {"type": "boolean", "description": "Press Enter after typing (default false)."}
                }),
                &["text"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    fn confirm(&self, args: &Value) -> Option<ConfirmRequest> {
        if args.get("submit").and_then(|v| v.as_bool()).unwrap_or(false) {
            let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
            Some(ConfirmRequest {
                title: "Submit this form?".to_string(),
                detail: format!(
                    "NEXUS will fill the field with \"{}\" and press Enter. This can send a message, post data or place an order.",
                    short(text, 80)
                ),
            })
        } else {
            None
        }
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let text = match req_str(&args, "text") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        if text.chars().count() > 2000 {
            return invalid("The text is too long for a form field (2000 characters at most).");
        }
        let selector = opt_str(&args, "selector");
        let clear = opt_bool(&args, "clear", true);
        let submit = opt_bool(&args, "submit", false);
        match self.deps.browser.type_text(selector.as_deref(), &text, clear, submit).await {
            Ok(outcome) => {
                if !outcome.verified {
                    return ToolOutcome::failure(
                        format!(
                            "The field shows \"{}\" after typing, not the requested text. It may be a rich editor or a formatted input; try clicking the field and using browser_press or type_text.",
                            short(&outcome.value, 80)
                        ),
                        false,
                    );
                }
                let mut summary = format!("Typed and verified the field value: \"{}\".", short(&outcome.value, 80));
                if outcome.submitted {
                    summary.push_str(" Pressed Enter to submit; check the page with browser_wait or browser_read.");
                }
                ToolOutcome::verified(summary).with_data(json!({
                    "value": outcome.value,
                    "submitted": outcome.submitted
                }))
            }
            Err(BrowserError::NotFound(m)) => ToolOutcome::failure(m, true),
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_press
// ---------------------------------------------------------------------------

pub struct BrowserPressTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserPressTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_press",
            "Press a key in the browser page: Enter, Tab, Escape, Backspace, Delete, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, PageUp, PageDown, Home, End or Space.",
            schema(json!({"key": {"type": "string"}}), &["key"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let key = match req_str(&args, "key") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        match self.deps.browser.press_key(&key).await {
            Ok(()) => ToolOutcome::success(format!("Pressed {key} in the browser page.")).with_data(json!({"key": key})),
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_wait
// ---------------------------------------------------------------------------

pub struct BrowserWaitTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserWaitTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_wait",
            "Wait until a CSS selector appears on the page or the page text contains a phrase.",
            schema(
                json!({
                    "selector": {"type": "string"},
                    "text": {"type": "string"},
                    "timeout_ms": {"type": "integer", "minimum": 200, "maximum": 30000}
                }),
                &[],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, args: Value, _ctx: &ToolContext) -> ToolOutcome {
        let selector = opt_str(&args, "selector");
        let text = opt_str(&args, "text");
        if selector.is_none() && text.is_none() {
            return invalid("Give a \"selector\" or \"text\" to wait for.");
        }
        let timeout_ms = opt_u64(&args, "timeout_ms", 6000, 200, 30_000);
        let what = match (&selector, &text) {
            (Some(s), _) => format!("selector \"{}\"", short(s, 60)),
            (None, Some(t)) => format!("text \"{}\"", short(t, 60)),
            _ => String::new(),
        };
        match self.deps.browser.wait_for(selector.as_deref(), text.as_deref(), timeout_ms).await {
            Ok(true) => ToolOutcome::verified(format!("Found {what} on the page.")),
            Ok(false) => ToolOutcome::failure(
                format!("{what} did not appear within {:.1} seconds.", timeout_ms as f64 / 1000.0),
                true,
            ),
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_screenshot
// ---------------------------------------------------------------------------

pub struct BrowserScreenshotTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserScreenshotTool {
    fn spec(&self) -> ToolSpec {
        spec("browser_screenshot", "Take a screenshot of the current browser page and show it in NEXUS.", schema(json!({}), &[]))
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, _args: Value, _ctx: &ToolContext) -> ToolOutcome {
        match self.deps.browser.screenshot().await {
            Ok(image) => {
                let summary = format!("Took a browser screenshot ({}x{}).", image.width, image.height);
                ToolOutcome::verified(summary).with_image(image)
            }
            Err(e) => browser_failure(e),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_download
// ---------------------------------------------------------------------------

pub struct BrowserDownloadTool;

#[async_trait]
impl Tool for BrowserDownloadTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_download",
            "Download a file (100 MB at most) from a direct http/https link into Desktop, Documents, Downloads or the NEXUS workspace. Executable file types are blocked and existing files are never replaced. Browser sign-ins are not used. Always asks the user for confirmation first.",
            schema(
                json!({
                    "url": {"type": "string"},
                    "path": {"type": "string", "description": "Target file or folder (default {downloads}). A folder keeps the file name from the URL."}
                }),
                &["url"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::FileWrite
    }
    fn confirm(&self, args: &Value) -> Option<ConfirmRequest> {
        let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("");
        let path = opt_str(args, "path").unwrap_or_else(|| "{downloads}".to_string());
        Some(ConfirmRequest {
            title: "Download this file?".to_string(),
            detail: format!("NEXUS will download \"{}\" to \"{}\".", short(url, 200), short(&path, 120)),
        })
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        // The engine checked FileWrite; a denied browser must block downloads too.
        if let Gate::Blocked(reason) = ctx.security.check(Permission::BrowserControl) {
            return invalid(reason);
        }
        let raw = match req_str(&args, "url") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let url = match ctx.security.check_url(&raw) {
            Ok(u) => u,
            Err(e) => return invalid(e),
        };
        let mut path = opt_str(&args, "path").unwrap_or_else(|| "{downloads}".to_string());
        if path.ends_with(['}', '/', '\\']) || ctx.security.expand_path(&path).is_dir() {
            path = format!("{path}/{}", nexus_browser::file_name_from_url(&url));
        }
        let target = match ctx.security.validate_write(&path) {
            Ok(p) => p,
            Err(e) => return invalid(e),
        };
        if target.exists() {
            return invalid(format!("{} already exists. Choose another file name.", target.display()));
        }
        let security = ctx.security.clone();
        let bytes = match nexus_browser::download(&url, &target, move |u| security.check_url(u)).await {
            Ok(n) => n,
            Err(e) => return browser_failure(e),
        };
        match std::fs::metadata(&target) {
            Ok(m) if m.len() == bytes => ToolOutcome::verified(format!("Downloaded {bytes} bytes to {}.", target.display()))
                .with_data(json!({"url": url, "path": target.to_string_lossy(), "bytes": bytes})),
            _ => ToolOutcome::failure(format!("The download to {} could not be verified.", target.display()), false),
        }
    }
}

// ---------------------------------------------------------------------------
// browser_close
// ---------------------------------------------------------------------------

pub struct BrowserCloseTool {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl Tool for BrowserCloseTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "browser_close",
            "Close the NEXUS browser tab and the browser process that NEXUS started.",
            schema(json!({}), &[]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::BrowserControl
    }
    async fn execute(&self, _args: Value, _ctx: &ToolContext) -> ToolOutcome {
        if !self.deps.browser.status().await.active {
            return ToolOutcome::verified("The NEXUS browser is not open.");
        }
        match self.deps.browser.close().await {
            Ok(()) => ToolOutcome::verified("Closed the NEXUS browser."),
            Err(e) => browser_failure(e),
        }
    }
}
