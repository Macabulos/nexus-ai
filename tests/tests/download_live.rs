//! browser_download against a local web server. Needs no browser and no desktop.

mod common;

use common::Harness;
use nexus_core::{ToolContext, ToolOutcome};
use nexus_security::{Permission, PermissionMode};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

async fn start_site() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_string();
            let (status, header, body) = match request.split_whitespace().nth(1).unwrap_or("/") {
                "/report.bin" => ("200 OK", "Content-Type: application/octet-stream".to_string(), "file-body"),
                "/moved.bin" => ("302 Found", format!("Location: http://localhost:{port}/report.bin"), ""),
                "/login.pdf" => ("200 OK", "Content-Type: text/html".to_string(), "<html>Sign in</html>"),
                _ => ("404 Not Found", "Content-Type: text/plain".to_string(), "missing"),
            };
            let reply = format!("HTTP/1.1 {status}\r\n{header}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = socket.write_all(reply.as_bytes()).await;
        }
    });
    port
}

async fn get(h: &Harness, url: &str, path: &str) -> ToolOutcome {
    let ctx = ToolContext {
        security: h.security.clone(),
        memory: h.memory.clone(),
        events: h.events.clone(),
        cancel: CancellationToken::new(),
        task_id: "download-test".to_string(),
        conversation_id: "download-test".to_string(),
    };
    let tool = h.engine.registry().get("browser_download").expect("tool is registered");
    let args = json!({"url": url, "path": path});
    assert!(tool.confirm(&args).is_some(), "downloads always ask first");
    tool.execute(args, &ctx).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_saves_the_file_and_enforces_the_security_policy() {
    let h = Harness::new("download");
    let base = format!("http://127.0.0.1:{}", start_site().await);
    let file = h.workspace_path("{workspace}/report.bin");

    // A folder target keeps the name from the URL.
    let out = get(&h, &format!("{base}/report.bin"), "{workspace}").await;
    assert!(out.ok && out.verified, "{}", out.summary);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "file-body");
    #[cfg(windows)]
    assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", file.display())).unwrap().contains("ZoneId=3"));

    // Existing files are kept.
    std::fs::write(&file, "mine").unwrap();
    let out = get(&h, &format!("{base}/report.bin"), "{workspace}").await;
    assert!(out.summary.contains("already exists"), "{}", out.summary);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");

    // Sign-in pages, HTTP errors, executables and outside folders leave nothing behind.
    for (url, path) in [
        ("/login.pdf", "{workspace}/login.pdf"),
        ("/missing.bin", "{workspace}/missing.bin"),
        ("/report.bin", "{workspace}/run.exe"),
        ("/report.bin", "{workspace}/../escape.bin"),
    ] {
        let out = get(&h, &format!("{base}{url}"), path).await;
        assert!(!out.ok, "{path}: {}", out.summary);
    }
    assert_eq!(std::fs::read_dir(&h.roots.workspace).unwrap().count(), 1);

    // Redirects follow the domain allowlist.
    let out = get(&h, &format!("{base}/moved.bin"), "{workspace}/ok.bin").await;
    assert!(out.ok, "{}", out.summary);
    h.security.add_domain("127.0.0.1").unwrap();
    h.security.set_domain_restricted(true);
    let out = get(&h, &format!("{base}/moved.bin"), "{workspace}/blocked.bin").await;
    assert!(!out.ok && out.summary.contains("allowlist"), "{}", out.summary);

    // Denying the browser also denies downloads.
    h.security.set_mode(Permission::BrowserControl, PermissionMode::Denied).unwrap();
    let out = get(&h, &format!("{base}/report.bin"), "{workspace}/denied.bin").await;
    assert!(!out.ok && out.summary.contains("denied"), "{}", out.summary);
    h.finish().await;
}
