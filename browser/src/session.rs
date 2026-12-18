//! One attached browser tab plus the high-level actions used by tools.

use crate::cdp::CdpClient;
use crate::{BrowserError, BResult, BrowserLink, ClickOutcome, PageInfo, PageText, SearchOutcome, SearchResult, TypeOutcome};
use nexus_core::ToolImage;
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};
use tokio::time::sleep;

pub struct Session {
    pub client: CdpClient,
    pub child: Option<Child>,
    pub port: u16,
    pub kind: String,
    pub profile_dir: PathBuf,
    pub target_id: String,
}

fn free_port() -> BResult<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// Launch Chrome/Edge with remote debugging, attach to the first tab and
/// enable the Page and Runtime domains.
pub async fn launch_session(
    profile_root: &PathBuf,
    kind: &str,
    headless: bool,
    start_url: Option<&str>,
    timeout: Duration,
) -> BResult<Session> {
    let exe = nexus_windows::browser_executable(kind).map_err(|e| BrowserError::NotAvailable(e.to_string()))?;
    let port = free_port()?;
    let profile_dir = profile_root.join(format!("{kind}-profile"));
    std::fs::create_dir_all(&profile_dir)?;

    let mut command = Command::new(&exe);
    command.args([
        format!("--remote-debugging-port={port}"),
        format!("--user-data-dir={}", profile_dir.display()),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--disable-search-engine-choice-screen".to_string(),
        "--disable-features=Translate".to_string(),
        "--remote-allow-origins=*".to_string(),
        "--window-size=1280,860".to_string(),
    ]);
    if headless {
        command.args(["--headless=new", "--disable-gpu"]);
    }
    command.arg(start_url.unwrap_or("about:blank"));
    command.stdin(std::process::Stdio::null());
    command.stdout(std::process::Stdio::null());
    command.stderr(std::process::Stdio::null());
    let mut child = command
        .spawn()
        .map_err(|e| BrowserError::NotAvailable(format!("Could not start {}: {e}", exe.display())))?;

    // Wait for the DevTools endpoint.
    let http = reqwest::Client::new();
    let started = Instant::now();
    let mut version: Option<Value> = None;
    while started.elapsed() < timeout {
        if let Ok(response) = http
            .get(format!("http://127.0.0.1:{port}/json/version"))
            .timeout(Duration::from_secs(2))
            .send()
            .await
        {
            if let Ok(value) = response.json::<Value>().await {
                version = Some(value);
                break;
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        sleep(Duration::from_millis(250)).await;
    }
    let Some(version) = version else {
        let _ = child.kill().await;
        return Err(BrowserError::NotAvailable(format!(
            "The browser did not open its debugging port within {} seconds.",
            timeout.as_secs()
        )));
    };
    let ws_url = version
        .get("webSocketDebuggerUrl")
        .and_then(|v| v.as_str())
        .ok_or_else(|| BrowserError::Cdp("The browser did not report a WebSocket URL.".to_string()))?
        .to_string();

    let mut client = CdpClient::connect(&ws_url).await?;
    // Find a page target or create one.
    let targets = client.send("Target.getTargets", json!({})).await?;
    let pages = targets
        .get("targetInfos")
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();
    let target_id = match pages
        .iter()
        .find(|t| t.get("type").and_then(|v| v.as_str()) == Some("page"))
        .and_then(|t| t.get("targetId"))
        .and_then(|v| v.as_str())
    {
        Some(id) => id.to_string(),
        None => {
            let created = client.send("Target.createTarget", json!({ "url": "about:blank" })).await?;
            created
                .get("targetId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| BrowserError::Cdp("Could not open a browser tab.".to_string()))?
                .to_string()
        }
    };
    let attached = client
        .send("Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }))
        .await?;
    let session_id = attached
        .get("sessionId")
        .and_then(|v| v.as_str())
        .ok_or_else(|| BrowserError::Cdp("Could not attach to the browser tab.".to_string()))?
        .to_string();
    client.session_id = Some(session_id);
    client.send("Page.enable", json!({})).await?;
    client.send("Runtime.enable", json!({})).await.ok();

    let mut session = Session {
        client,
        child: Some(child),
        port,
        kind: kind.to_string(),
        profile_dir,
        target_id,
    };
    if let Some(url) = start_url {
        if !url.is_empty() && url != "about:blank" {
            session.navigate(url, Duration::from_secs(25)).await?;
        }
    }
    Ok(session)
}

impl Session {
    /// True while the browser we started is still running (or an attached
    /// browser still answers).
    pub async fn is_alive(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            return matches!(child.try_wait(), Ok(None));
        }
        self.client.evaluate("1+1").await.is_ok()
    }

    pub fn launched_by_nexus(&self) -> bool {
        self.child.is_some()
    }

    pub fn browser_name(&self) -> &'static str {
        match self.kind.as_str() {
            "msedge" => "Microsoft Edge",
            "firefox" => "Mozilla Firefox",
            "brave" => "Brave",
            _ => "Google Chrome",
        }
    }

    /// Poll `document.readyState` until the page finished loading.
    pub async fn wait_loaded(&mut self, timeout: Duration) -> BResult<()> {
        let started = Instant::now();
        loop {
            if let Ok(Value::String(state)) = self.client.evaluate("document.readyState").await {
                if state == "complete" {
                    sleep(Duration::from_millis(150)).await;
                    return Ok(());
                }
            }
            if started.elapsed() >= timeout {
                return Err(BrowserError::Navigation(format!(
                    "The page did not finish loading within {} seconds.",
                    timeout.as_secs()
                )));
            }
            sleep(Duration::from_millis(150)).await;
        }
    }

    pub async fn page_info(&mut self) -> BResult<PageInfo> {
        let info = self
            .client
            .evaluate("({ url: location.href, title: document.title || '' })")
            .await?;
        Ok(PageInfo {
            url: info.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            title: info.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        })
    }

    /// Navigate the current tab and wait until the page reports "complete".
    pub async fn navigate(&mut self, url: &str, timeout: Duration) -> BResult<PageInfo> {
        let result = self.client.send("Page.navigate", json!({ "url": url })).await?;
        if let Some(error_text) = result.get("errorText").and_then(|v| v.as_str()) {
            if !error_text.is_empty() {
                return Err(BrowserError::Navigation(format!("Could not open {url}: {error_text}")));
            }
        }
        self.wait_loaded(timeout).await?;
        self.page_info().await
    }

    /// Extract the visible text of the page.
    pub async fn read_text(&mut self, max_chars: usize) -> BResult<PageText> {
        let text = self
            .client
            .evaluate("document.body ? (document.body.innerText || document.body.textContent || '') : ''")
            .await?
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string();
        let total = text.chars().count();
        let truncated = total > max_chars;
        let text = if truncated {
            text.chars().take(max_chars).collect::<String>()
        } else {
            text
        };
        let info = self.page_info().await?;
        Ok(PageText {
            url: info.url,
            title: info.title,
            text,
            truncated,
        })
    }

    /// Collect visible links on the page.
    pub async fn links(&mut self, limit: usize) -> BResult<Vec<BrowserLink>> {
        let limit = limit.clamp(1, 100);
        let js = format!(
            r#"(() => {{
                const out = [];
                const seen = new Set();
                for (const a of document.querySelectorAll('a[href]')) {{
                    if (out.length >= {limit}) break;
                    const rect = a.getBoundingClientRect();
                    if (rect.width === 0 || rect.height === 0) continue;
                    const href = a.href || '';
                    const text = (a.innerText || a.getAttribute('aria-label') || '').trim().replace(/\s+/g, ' ');
                    if (!href.startsWith('http') || !text || seen.has(href)) continue;
                    seen.add(href);
                    out.push({{ text: text.slice(0, 140), url: href }});
                }}
                return out;
            }})()"#
        );
        let value = self.client.evaluate(&js).await?;
        let mut links = Vec::new();
        if let Some(items) = value.as_array() {
            for item in items {
                links.push(BrowserLink {
                    text: item.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    url: item.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                });
            }
        }
        Ok(links)
    }

    fn search_url(engine: &str, query: &str) -> String {
        let encoded: String = query
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                b' ' => "+".to_string(),
                other => format!("%{other:02X}"),
            })
            .collect();
        match engine {
            "bing" => format!("https://www.bing.com/search?q={encoded}"),
            "google" => format!("https://www.google.com/search?q={encoded}"),
            "brave" => format!("https://search.brave.com/search?q={encoded}"),
            _ => format!("https://html.duckduckgo.com/html/?q={encoded}"),
        }
    }

    /// Search the web with DuckDuckGo (default), Bing, Google or Brave, and
    /// return the top results.
    pub async fn search(&mut self, query: &str, engine: Option<&str>) -> BResult<SearchOutcome> {
        let engine = engine.unwrap_or("duckduckgo").trim().to_lowercase();
        let engine = match engine.as_str() {
            "duckduckgo" | "ddg" => "duckduckgo",
            "bing" => "bing",
            "google" => "google",
            "brave" => "brave",
            other => {
                return Err(BrowserError::Navigation(format!(
                    "Unknown search engine \"{other}\". Use duckduckgo, bing, google or brave."
                )))
            }
        };
        let url = Self::search_url(engine, query);
        let info = self.navigate(&url, Duration::from_secs(25)).await?;

        // Wait until result markup shows up (search pages render dynamically).
        let started = Instant::now();
        loop {
            let count = self
                .client
                .evaluate("document.querySelectorAll('.result, li.b_algo, div.MjjYud, div.g, h2 a, h3 a').length")
                .await
                .ok()
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            if count > 0 || started.elapsed() > Duration::from_secs(7) {
                break;
            }
            sleep(Duration::from_millis(300)).await;
        }

        let extract = r#"(() => {
            const out = [];
            const seen = new Set();
            const add = (a, snippetEl) => {
                if (!a || out.length >= 8) return;
                const title = (a.innerText || '').trim().replace(/\s+/g, ' ');
                const href = a.href || '';
                if (!title || !href.startsWith('http') || seen.has(href)) return;
                seen.add(href);
                out.push({
                    title: title.slice(0, 160),
                    url: href,
                    snippet: snippetEl ? (snippetEl.innerText || '').trim().replace(/\s+/g, ' ').slice(0, 260) : ''
                });
            };
            document.querySelectorAll('.result').forEach(r => add(r.querySelector('a.result__a'), r.querySelector('.result__snippet')));
            if (!out.length) document.querySelectorAll('#b_results > li.b_algo').forEach(li => add(li.querySelector('h2 a'), li.querySelector('.b_caption p, p')));
            if (!out.length) document.querySelectorAll('div.MjjYud, div.g').forEach(g => { const h = g.querySelector('a h3'); add(h ? h.closest('a') : g.querySelector('a[href^="http"]'), g.querySelector('div.VwiC3b, span.aCOpRe, div.snippet')); });
            if (!out.length) document.querySelectorAll('h2 a, h3 a').forEach(a => add(a, a.closest('div, li') ? a.closest('div, li').querySelector('p') : null));
            return out;
        })()"#;
        let value = self.client.evaluate(extract).await?;
        let mut results = Vec::new();
        if let Some(items) = value.as_array() {
            for item in items {
                results.push(SearchResult {
                    title: item.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    url: item.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    snippet: item.get("snippet").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                });
            }
        }
        let final_info = self.page_info().await.unwrap_or(info);
        Ok(SearchOutcome {
            engine: engine.to_string(),
            url: final_info.url,
            title: final_info.title,
            results,
        })
    }

    /// Click an element found by CSS selector and/or visible text, using real
    /// mouse events at the element's centre.
    pub async fn click(&mut self, selector: Option<&str>, text: Option<&str>) -> BResult<ClickOutcome> {
        if selector.is_none() && text.is_none() {
            return Err(BrowserError::Navigation("Give a CSS selector or link text to click.".to_string()));
        }
        let js = format!(
            r#"(() => {{
                const selector = {sel};
                const text = {txt};
                let el = null;
                if (selector) {{
                    try {{ el = document.querySelector(selector); }} catch (e) {{ return {{ error: 'Invalid CSS selector: ' + e.message }}; }}
                }}
                if (!el && text) {{
                    const needle = text.trim().toLowerCase();
                    const all = Array.from(document.querySelectorAll('a, button, [role="button"], [role="link"], [role="tab"], [role="menuitem"], input[type="submit"], input[type="button"], summary, label'));
                    const visible = all.filter(e => e.getClientRects().length > 0);
                    const label = e => ((e.innerText || e.value || e.getAttribute('aria-label') || '') + '').trim().replace(/\s+/g, ' ');
                    el = visible.find(e => label(e).toLowerCase() === needle)
                        || visible.find(e => label(e).toLowerCase().includes(needle) && label(e).length <= needle.length * 4 + 40);
                }}
                if (!el) return {{ error: 'not found' }};
                el.scrollIntoView({{ block: 'center', inline: 'center' }});
                const r = el.getBoundingClientRect();
                return {{
                    x: r.left + r.width / 2,
                    y: r.top + r.height / 2,
                    width: r.width,
                    height: r.height,
                    tag: el.tagName,
                    label: ((el.innerText || el.value || el.getAttribute('aria-label') || '') + '').trim().replace(/\s+/g, ' ').slice(0, 90)
                }};
            }})()"#,
            sel = selector.map(js_string).unwrap_or_else(|| "null".to_string()),
            txt = text.map(js_string).unwrap_or_else(|| "null".to_string()),
        );
        let target = self.client.evaluate(&js).await?;
        if let Some(error) = target.get("error").and_then(|v| v.as_str()) {
            return Err(BrowserError::NotFound(if error == "not found" {
                format!(
                    "No clickable element matches {}.",
                    selector
                        .map(|s| format!("selector \"{s}\""))
                        .or_else(|| text.map(|t| format!("text \"{t}\"")))
                        .unwrap_or_default()
                )
            } else {
                error.to_string()
            }));
        }
        let x = target.get("x").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        let y = target.get("y").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        let width = target.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let height = target.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if x < 0.0 || y < 0.0 || width <= 0.0 || height <= 0.0 {
            return Err(BrowserError::NotFound("The element is not visible.".to_string()));
        }
        let label = target.get("label").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let tag = target.get("tag").and_then(|v| v.as_str()).unwrap_or("").to_string();

        self.client
            .send("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y }))
            .await?;
        self.client
            .send(
                "Input.dispatchMouseEvent",
                json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "buttons": 1, "clickCount": 1 }),
            )
            .await?;
        sleep(Duration::from_millis(40)).await;
        self.client
            .send(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "buttons": 0, "clickCount": 1 }),
            )
            .await?;
        sleep(Duration::from_millis(120)).await;

        Ok(ClickOutcome {
            description: if label.is_empty() {
                tag
            } else {
                format!("{tag} \"{label}\"")
            },
            x,
            y,
        })
    }

    /// Focus a field (optional selector), insert text and read the value back.
    /// With `submit`, press Enter afterwards.
    pub async fn type_text(
        &mut self,
        selector: Option<&str>,
        text: &str,
        clear_first: bool,
        submit: bool,
    ) -> BResult<TypeOutcome> {
        let js = format!(
            r#"(() => {{
                const selector = {sel};
                let el = null;
                if (selector) {{
                    try {{ el = document.querySelector(selector); }} catch (e) {{ return {{ error: 'Invalid CSS selector: ' + e.message }}; }}
                    if (!el) return {{ error: 'not found' }};
                    el.scrollIntoView({{ block: 'center', inline: 'center' }});
                    el.focus();
                    if ({clear}) {{
                        if ('value' in el && typeof el.select === 'function') {{ el.select(); }}
                        else if (el.isContentEditable) {{ document.execCommand('selectAll', false, null); }}
                    }}
                }} else {{
                    el = document.activeElement;
                    if (!el || el === document.body) return {{ error: 'no focus' }};
                    if ({clear}) {{
                        if ('value' in el && typeof el.select === 'function') {{ el.select(); }}
                        else if (el.isContentEditable) {{ document.execCommand('selectAll', false, null); }}
                    }}
                }}
                const tag = el.tagName || '';
                const type = (el.getAttribute && el.getAttribute('type') || '').toLowerCase();
                return {{ ok: true, tag: tag, type: type, editable: ('value' in el) || el.isContentEditable }};
            }})()"#,
            sel = selector.map(js_string).unwrap_or_else(|| "null".to_string()),
            clear = if clear_first { "true" } else { "false" },
        );
        let focus = self.client.evaluate(&js).await?;
        if let Some(error) = focus.get("error").and_then(|v| v.as_str()) {
            return Err(match error {
                "not found" => BrowserError::NotFound(format!(
                    "No field matches selector \"{}\".",
                    selector.unwrap_or("")
                )),
                "no focus" => BrowserError::NotFound("No field has focus. Give a CSS selector.".to_string()),
                other => BrowserError::Navigation(other.to_string()),
            });
        }

        // Real text insertion through the browser input pipeline.
        self.client.send("Input.insertText", json!({ "text": text })).await?;
        sleep(Duration::from_millis(120)).await;

        let read_back = self
            .client
            .evaluate("(() => { const el = document.activeElement; if (!el) return ''; if ('value' in el) return String(el.value ?? ''); return (el.innerText || ''); })()")
            .await?
            .as_str()
            .unwrap_or("")
            .to_string();

        let mut submitted = false;
        if submit {
            self.press_key("Enter").await?;
            submitted = true;
            sleep(Duration::from_millis(250)).await;
        }
        let normalized = read_back.replace("\r\n", "\n");
        let wanted = text.replace("\r\n", "\n");
        let verified = normalized.contains(&wanted) || read_back.trim() == text.trim();
        Ok(TypeOutcome {
            value: read_back,
            verified,
            submitted,
            submitted_by: if submit { "Enter".to_string() } else { String::new() },
        })
    }

    /// Press a named key (Enter, Tab, Escape, Backspace, Delete, arrows,
    /// PageUp, PageDown, Home, End, Space).
    pub async fn press_key(&mut self, key: &str) -> BResult<()> {
        let (name, code, vk, text): (&str, &str, i64, Option<&str>) = match key.trim().to_lowercase().as_str() {
            "enter" | "return" => ("Enter", "Enter", 13, Some("\r")),
            "tab" => ("Tab", "Tab", 9, None),
            "escape" | "esc" => ("Escape", "Escape", 27, None),
            "backspace" => ("Backspace", "Backspace", 8, None),
            "delete" | "del" => ("Delete", "Delete", 46, None),
            "arrowdown" | "down" => ("ArrowDown", "ArrowDown", 40, None),
            "arrowup" | "up" => ("ArrowUp", "ArrowUp", 38, None),
            "arrowleft" | "left" => ("ArrowLeft", "ArrowLeft", 37, None),
            "arrowright" | "right" => ("ArrowRight", "ArrowRight", 39, None),
            "pagedown" | "pgdn" => ("PageDown", "PageDown", 34, None),
            "pageup" | "pgup" => ("PageUp", "PageUp", 33, None),
            "home" => ("Home", "Home", 36, None),
            "end" => ("End", "End", 35, None),
            "space" => (" ", "Space", 32, Some(" ")),
            other => {
                return Err(BrowserError::Navigation(format!(
                    "Unknown key \"{other}\". Use Enter, Tab, Escape, Backspace, Delete, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, PageUp, PageDown, Home, End or Space."
                )))
            }
        };
        let mut down = json!({
            "type": "rawKeyDown",
            "key": name,
            "code": code,
            "windowsVirtualKeyCode": vk,
            "nativeVirtualKeyCode": vk,
        });
        if let Some(text) = text {
            down["type"] = json!("keyDown");
            down["text"] = json!(text);
            down["unmodifiedText"] = json!(text);
        }
        self.client.send("Input.dispatchKeyEvent", down).await?;
        self.client
            .send(
                "Input.dispatchKeyEvent",
                json!({
                    "type": "keyUp",
                    "key": name,
                    "code": code,
                    "windowsVirtualKeyCode": vk,
                    "nativeVirtualKeyCode": vk,
                }),
            )
            .await?;
        Ok(())
    }

    /// Wait until a selector exists or the page text contains `text`.
    pub async fn wait_for(&mut self, selector: Option<&str>, text: Option<&str>, timeout_ms: u64) -> BResult<bool> {
        if selector.is_none() && text.is_none() {
            return Err(BrowserError::Navigation("Give a selector or text to wait for.".to_string()));
        }
        let js = match (selector, text) {
            (Some(sel), _) => format!(
                "(() => {{ try {{ return !!document.querySelector({}); }} catch (e) {{ return false; }} }})()",
                js_string(sel)
            ),
            (None, Some(text)) => format!(
                "(() => {{ const t = document.body ? (document.body.innerText || '') : ''; return t.toLowerCase().includes({}); }})()",
                js_string(&text.to_lowercase())
            ),
            _ => unreachable!(),
        };
        let started = Instant::now();
        let timeout = Duration::from_millis(timeout_ms.clamp(100, 60_000));
        loop {
            if let Ok(Value::Bool(true)) = self.client.evaluate(&js).await {
                return Ok(true);
            }
            if started.elapsed() >= timeout {
                return Ok(false);
            }
            sleep(Duration::from_millis(250)).await;
        }
    }

    /// Capture a PNG screenshot of the page.
    pub async fn screenshot(&mut self) -> BResult<ToolImage> {
        let size = self
            .client
            .evaluate("({ w: Math.round(window.innerWidth * (window.devicePixelRatio || 1)), h: Math.round(window.innerHeight * (window.devicePixelRatio || 1)) })")
            .await
            .unwrap_or(Value::Null);
        let width = size.get("w").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let height = size.get("h").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let result = self
            .client
            .send("Page.captureScreenshot", json!({ "format": "png", "captureBeyondViewport": false }))
            .await?;
        let data = result
            .get("data")
            .and_then(|v| v.as_str())
            .ok_or_else(|| BrowserError::Cdp("The browser returned no screenshot data.".to_string()))?;
        ToolImage::from_png_base64(width, height, data).map_err(BrowserError::Cdp)
    }

    /// Close the browser if NEXUS started it. Attached browsers stay open.
    pub async fn shutdown(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }
}
