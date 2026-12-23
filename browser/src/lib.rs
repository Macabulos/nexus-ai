//! Browser automation for NEXUS over the Chrome DevTools Protocol.
//!
//! NEXUS starts Google Chrome or Microsoft Edge with a separate profile and a
//! local debugging port, attaches to the tab and drives it: navigate, search,
//! read the page, click, fill fields, press keys, wait and take screenshots.
//! Every action is checked against the page state where possible.

pub mod cdp;
mod download;
pub mod session;

pub use download::{download, file_name_from_url};

use nexus_core::ToolImage;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error("{0}")]
    NotAvailable(String),
    #[error("{0}")]
    Navigation(String),
    #[error("{0}")]
    Script(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Cdp(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type BResult<T> = Result<T, BrowserError>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageInfo {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageText {
    pub url: String,
    pub title: String,
    pub text: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserLink {
    pub text: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchOutcome {
    pub engine: String,
    pub url: String,
    pub title: String,
    pub results: Vec<SearchResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClickOutcome {
    pub description: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeOutcome {
    pub value: String,
    pub verified: bool,
    pub submitted: bool,
    pub submitted_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserStatus {
    pub active: bool,
    pub browser: Option<String>,
    pub launched: bool,
    pub port: Option<u16>,
    pub url: Option<String>,
    pub title: Option<String>,
}

/// Owns the current browser session (one tab).
pub struct BrowserManager {
    session: Mutex<Option<session::Session>>,
    profile_root: PathBuf,
}

impl BrowserManager {
    /// `profile_root` is where NEXUS keeps its own browser profile folder.
    pub fn new(profile_root: PathBuf) -> Self {
        Self {
            session: Mutex::new(None),
            profile_root,
        }
    }

    async fn ensure<'a>(
        &self,
        guard: &'a mut Option<session::Session>,
        kind: Option<&str>,
        headless: bool,
    ) -> BResult<&'a mut session::Session> {
        let alive = match guard.as_mut() {
            Some(session) => session.is_alive().await,
            None => false,
        };
        if !alive {
            *guard = None;
            let kind = kind.unwrap_or_else(|| {
                ["chrome", "msedge", "brave"]
                    .into_iter()
                    .find(|k| nexus_windows::browser_executable(k).is_ok())
                    .unwrap_or("chrome")
            });
            let session = session::launch_session(
                &self.profile_root,
                kind,
                headless,
                None,
                Duration::from_secs(20),
            )
            .await?;
            *guard = Some(session);
        }
        Ok(guard.as_mut().expect("session was just opened"))
    }

    /// Current browser status (no launch).
    pub async fn status(&self) -> BrowserStatus {
        let mut guard = self.session.lock().await;
        let Some(session) = guard.as_mut() else {
            return BrowserStatus {
                active: false,
                browser: None,
                launched: false,
                port: None,
                url: None,
                title: None,
            };
        };
        let alive = session.is_alive().await;
        if !alive {
            *guard = None;
            return BrowserStatus {
                active: false,
                browser: None,
                launched: false,
                port: None,
                url: None,
                title: None,
            };
        }
        let info = session.page_info().await.ok();
        BrowserStatus {
            active: true,
            browser: Some(session.browser_name().to_string()),
            launched: session.launched_by_nexus(),
            port: Some(session.port),
            url: info.as_ref().map(|i| i.url.clone()),
            title: info.map(|i| i.title),
        }
    }

    /// Open a URL in the NEXUS browser tab, starting the browser if needed.
    /// The caller must validate the URL against the security policy first.
    pub async fn open(&self, url: &str, kind: Option<&str>, headless: bool) -> BResult<PageInfo> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, kind, headless).await?;
        session.navigate(url, Duration::from_secs(25)).await
    }

    /// Run a web search and return the top results.
    pub async fn search(&self, query: &str, engine: Option<&str>, kind: Option<&str>) -> BResult<SearchOutcome> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, kind, false).await?;
        session.search(query, engine).await
    }

    pub async fn read_text(&self, max_chars: usize) -> BResult<PageText> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, None, false).await?;
        session.read_text(max_chars).await
    }

    pub async fn links(&self, limit: usize) -> BResult<Vec<BrowserLink>> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, None, false).await?;
        session.links(limit).await
    }

    pub async fn click(&self, selector: Option<&str>, text: Option<&str>) -> BResult<ClickOutcome> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, None, false).await?;
        session.click(selector, text).await
    }

    pub async fn type_text(
        &self,
        selector: Option<&str>,
        text: &str,
        clear_first: bool,
        submit: bool,
    ) -> BResult<TypeOutcome> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, None, false).await?;
        session.type_text(selector, text, clear_first, submit).await
    }

    pub async fn press_key(&self, key: &str) -> BResult<()> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, None, false).await?;
        session.press_key(key).await
    }

    pub async fn wait_for(&self, selector: Option<&str>, text: Option<&str>, timeout_ms: u64) -> BResult<bool> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, None, false).await?;
        session.wait_for(selector, text, timeout_ms).await
    }

    pub async fn screenshot(&self) -> BResult<ToolImage> {
        let mut guard = self.session.lock().await;
        let session = self.ensure(&mut guard, None, false).await?;
        session.screenshot().await
    }

    /// Close the browser tab and the browser process if NEXUS started it.
    pub async fn close(&self) -> BResult<()> {
        let mut guard = self.session.lock().await;
        if let Some(mut session) = guard.take() {
            session.shutdown().await;
        }
        Ok(())
    }
}

/// URL-encode a search query (exposed for tests).
pub fn encode_query(query: &str) -> String {
    query
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// Build the search URL for an engine ("duckduckgo", "bing", "google", "brave").
pub fn search_url(engine: &str, query: &str) -> Option<String> {
    let encoded = encode_query(query);
    match engine.trim().to_lowercase().as_str() {
        "duckduckgo" | "ddg" => Some(format!("https://html.duckduckgo.com/html/?q={encoded}")),
        "bing" => Some(format!("https://www.bing.com/search?q={encoded}")),
        "google" => Some(format!("https://www.google.com/search?q={encoded}")),
        "brave" => Some(format!("https://search.brave.com/search?q={encoded}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_queries_and_builds_search_urls() {
        assert_eq!(encode_query("rust tutorials"), "rust+tutorials");
        assert_eq!(encode_query("a&b=c"), "a%26b%3Dc");
        assert_eq!(
            search_url("bing", "hello world").unwrap(),
            "https://www.bing.com/search?q=hello+world"
        );
        assert!(search_url("duckduckgo", "x").unwrap().starts_with("https://html.duckduckgo.com/html/?q=x"));
        assert!(search_url("nope", "x").is_none());
    }
}
