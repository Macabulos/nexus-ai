//! Save a file from the web to disk.

use crate::{BResult, BrowserError};
use std::path::Path;
use url::Url;

// shortcut: the file is held in memory so a cancelled step leaves nothing on disk, stream to a temp file for larger downloads.
const MAX_BYTES: usize = 100 * 1024 * 1024;

fn web_error(e: reqwest::Error) -> BrowserError {
    let cause = std::error::Error::source(&e).map(|s| format!(" ({s})")).unwrap_or_default();
    BrowserError::Navigation(format!("The download failed: {e}{cause}"))
}

/// Last part of the URL path as a safe file name, or "download".
pub fn file_name_from_url(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments()?.next_back().map(|s| s.replace("%20", " ")))
        .map(|s| s.replace(['<', '>', ':', '"', '|', '?', '*', '\\'], "_"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "download".to_string())
}

/// Download `url` to the new file `target` and return its size. `allow` checks every redirect.
// shortcut: browser cookies are not sent, pass them from the CDP session when sign-in downloads are needed.
pub async fn download(
    url: &str,
    target: &Path,
    allow: impl Fn(&str) -> Result<String, String> + Send + Sync + 'static,
) -> BResult<u64> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("NEXUS/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() > 10 {
                return attempt.error("too many redirects");
            }
            match allow(attempt.url().as_str()) {
                Ok(_) => attempt.follow(),
                Err(e) => attempt.error(e),
            }
        }))
        .build()
        .map_err(web_error)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(web_error)?;

    let is_html = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_lowercase().starts_with("text/html"));
    let wants_html = target
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    if is_html && !wants_html {
        return Err(BrowserError::Navigation(
            "The link returned a web page, not a file. It may need a sign-in or a different link.".to_string(),
        ));
    }

    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(web_error)? {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(BrowserError::Navigation("The file is larger than the 100 MB download limit.".to_string()));
        }
        body.extend_from_slice(&chunk);
    }

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // create_new: never replace a file that appeared while downloading.
    let mut file = std::fs::File::create_new(target)?;
    if let Err(e) = std::io::Write::write_all(&mut file, &body) {
        drop(file);
        let _ = std::fs::remove_file(target);
        return Err(e.into());
    }
    // Mark the file as "from the internet" so SmartScreen and Office Protected View apply.
    #[cfg(windows)]
    let _ = std::fs::write(format!("{}:Zone.Identifier", target.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
    Ok(body.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_files_from_urls() {
        assert_eq!(file_name_from_url("https://a.test/x/My%20File.pdf?v=1#p"), "My File.pdf");
        assert_eq!(file_name_from_url("https://a.test/a:b*.txt"), "a_b_.txt");
        assert_eq!(file_name_from_url("https://a.test/"), "download");
    }
}
