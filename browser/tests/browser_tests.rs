//! Live browser automation test: starts headless Chrome against a local test
//! site and drives it through the real DevTools Protocol.

use nexus_browser::BrowserManager;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn start_site() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { break };
            tokio::spawn(async move {
                let mut buf = [0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .to_string();
                let body = if path.starts_with("/second") {
                    "<!doctype html><html><head><title>Second Page</title></head><body><h1>Second page</h1><p>Unique text: zebra-42.</p></body></html>".to_string()
                } else {
                    "<!doctype html><html><head><title>Nexus Test Home</title></head><body><h1>Welcome to the NEXUS test site</h1><a href=\"/second\">Second page link</a><p><input id=\"name\" type=\"text\" /><button id=\"go\" onclick=\"document.getElementById('out').innerText = 'clicked:' + document.getElementById('name').value\">Send</button></p><div id=\"out\">idle</div></body></html>".to_string()
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    (format!("http://{addr}"), handle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn headless_browser_navigates_clicks_and_types() {
    let (base, server) = start_site().await;
    let profile = std::env::temp_dir().join(format!("nexus-browser-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&profile);
    let manager = Arc::new(BrowserManager::new(profile.clone()));

    // Open the first page.
    let info = manager
        .open(&format!("{base}/"), Some("chrome"), true)
        .await
        .expect("browser opens the local page");
    assert!(info.title.contains("Nexus Test Home"), "{info:?}");
    assert!(info.url.starts_with(&base), "{info:?}");

    let status = manager.status().await;
    assert!(status.active && status.launched, "{status:?}");
    assert_eq!(status.browser.as_deref(), Some("Google Chrome"));
    assert!(status.port.is_some());

    // Read text and links.
    let page = manager.read_text(10_000).await.unwrap();
    assert!(page.text.contains("Welcome to the NEXUS test site"), "{}", page.text);
    assert!(!page.truncated);
    let short = manager.read_text(10).await.unwrap();
    assert!(short.truncated);
    assert_eq!(short.text.chars().count(), 10);
    let links = manager.links(10).await.unwrap();
    assert!(
        links.iter().any(|l| l.text.contains("Second page link") && l.url.ends_with("/second")),
        "{links:?}"
    );

    // Type into a field and click a button by its visible text.
    let typed = manager.type_text(Some("#name"), "Nexus", true, false).await.unwrap();
    assert_eq!(typed.value, "Nexus");
    assert!(typed.verified);
    assert!(!typed.submitted);
    let click = manager.click(None, Some("Send")).await.unwrap();
    assert!(click.description.contains("Send"), "{}", click.description);
    assert!(
        manager.wait_for(None, Some("clicked:Nexus"), 4000).await.unwrap(),
        "the button handler must update the result div"
    );

    // Click a link by text and verify navigation by its unique content.
    manager.click(None, Some("Second page link")).await.unwrap();
    assert!(
        manager.wait_for(None, Some("zebra-42"), 6000).await.unwrap(),
        "the link must navigate to the second page"
    );
    let status = manager.status().await;
    let title = status.title.clone().unwrap_or_default();
    assert!(title.contains("Second Page"), "{status:?}");

    // Errors are clear.
    let err = manager.click(None, Some("No such button")).await.unwrap_err();
    assert!(err.to_string().contains("No clickable element"), "{err}");
    let err = manager.type_text(Some("#missing"), "x", true, false).await.unwrap_err();
    assert!(err.to_string().contains("No field matches"), "{err}");
    assert!(manager.press_key("nonsense").await.is_err());

    // Screenshot is a real PNG.
    let shot = manager.screenshot().await.unwrap();
    assert!(shot.data_url.starts_with("data:image/png;base64,"));
    assert!(shot.png.len() > 500);
    assert_eq!(&shot.png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    // Close the browser NEXUS started.
    manager.close().await.unwrap();
    let status = manager.status().await;
    assert!(!status.active, "{status:?}");

    let _ = std::fs::remove_dir_all(&profile);
    server.abort();
}
