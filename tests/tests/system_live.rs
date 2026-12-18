//! Live desktop tests against the real Windows session: clipboard, OCR, and
//! real app control (Notepad launch -> focus -> type -> close).
//!
//! NOTE: this file opens and closes Notepad for a few seconds. Run it on an
//! interactive, unlocked desktop.

mod common;

use common::{notepad_windows, Harness};
use nexus_core::ToolContext;
use nexus_security::Permission;
use nexus_vision::ElementQuery;
use serde_json::json;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn ctx(h: &Harness) -> ToolContext {
    ToolContext {
        security: h.security.clone(),
        memory: h.memory.clone(),
        events: h.events.clone(),
        cancel: CancellationToken::new(),
        task_id: "live-test".to_string(),
        conversation_id: "live-test".to_string(),
    }
}

async fn run_tool(h: &Harness, name: &str, args: serde_json::Value) -> nexus_core::ToolOutcome {
    let tool = h.engine.registry().get(name).unwrap_or_else(|| panic!("tool {name} is not registered"));
    tool.execute(args, &ctx(h)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clipboard_write_and_read_roundtrip() {
    let h = Harness::new("clip");
    h.allow(Permission::Clipboard);
    let previous = nexus_computer::read_clipboard().unwrap_or_default();
    let marker = format!("NEXUS clipboard live test {}", common::short_id());

    let out = run_tool(&h, "clipboard", json!({"action": "write", "text": marker})).await;
    assert!(out.ok && out.verified, "write failed: {}", out.summary);

    let out = run_tool(&h, "clipboard", json!({"action": "read"})).await;
    assert!(out.ok && out.verified, "read failed: {}", out.summary);
    assert!(out.summary.contains(&marker), "clipboard did not keep the text: {}", out.summary);
    assert_eq!(out.data["text"].as_str(), Some(marker.as_str()));

    // Put the user's clipboard back the way it was.
    if !previous.is_empty() {
        let _ = run_tool(&h, "clipboard", json!({"action": "write", "text": previous})).await;
    }
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn windows_ocr_reads_the_real_screen_when_available() {
    let h = Harness::new("ocr");
    if !h.vision.ocr_available() {
        eprintln!("SKIPPED: Windows OCR is not available on this machine (no OCR language installed).");
        h.finish().await;
        return;
    }
    let (image, ocr) = h
        .vision
        .screenshot_with_ocr()
        .await
        .expect("screenshot with OCR must succeed when OCR is available");
    assert!(image.width > 100 && image.height > 100, "captured {}x{}", image.width, image.height);
    eprintln!(
        "OCR captured {}x{} screen, read {} characters in {} lines",
        image.width,
        image.height,
        ocr.text.chars().count(),
        ocr.lines.len()
    );
    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notepad_launch_focus_type_and_close() {
    let h = Harness::new("notepad");
    for p in [
        Permission::AppControl,
        Permission::InputControl,
        Permission::SystemInfo,
        Permission::ScreenCapture,
    ] {
        h.allow(p);
    }
    if !notepad_windows().is_empty() {
        eprintln!("SKIPPED: a Notepad window is already open; leaving the user's document alone.");
        h.finish().await;
        return;
    }

    let convo = h.new_conversation();

    // 1. Launch through the full task pipeline (planner -> permission -> tool).
    let opened = h.engine.run_turn(&convo, "Open notepad", None).await;
    eprintln!("open reply: {}", opened.reply.lines().next().unwrap_or(""));
    let mut win = None;
    for _ in 0..60 {
        if let Some(w) = notepad_windows().into_iter().next() {
            win = Some(w);
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let Some(win) = win else {
        let detail = format!("Notepad window did not appear. reply: {}", opened.reply);
        force_cleanup_notepad(&h).await;
        panic!("{detail}");
    };
    assert!(!win.title.is_empty(), "Notepad window has no title");
    eprintln!("notepad window: \"{}\" (pid {})", win.title, win.process_id);

    // 2. Focus it and type into the editor.
    let focused = h.engine.run_turn(&convo, "Focus notepad", None).await;
    eprintln!("focus reply: {}", focused.reply.lines().next().unwrap_or(""));
    tokio::time::sleep(Duration::from_millis(400)).await;

    // Windows 11 Notepad can restore an unsaved tab; start from an empty document.
    let cleared = run_tool(&h, "press_keys", json!({"keys": ["ctrl+a", "delete"]})).await;
    eprintln!("clear reply: {}", cleared.summary);
    tokio::time::sleep(Duration::from_millis(350)).await;
    if let Some(before) = h.vision.focused_value().await {
        assert!(before.is_empty(), "could not clear the restored Notepad document: {before:?}");
    }

    let text = "Hello from the NEXUS live test";
    let typed = h.engine.run_turn(&convo, &format!("Type {text}"), None).await;
    eprintln!("type reply: {}", typed.reply.replace('\n', " | "));
    assert!(
        typed.reply.contains("Typed") || typed.reply.contains("type"),
        "typing did not run: {}",
        typed.reply
    );
    tokio::time::sleep(Duration::from_millis(500)).await;

    // 3. Verify the text independently: UIA focused value first, then OCR.
    let mut verified_text = false;
    match h.vision.focused_value().await {
        Some(value) if value.contains(text) => {
            verified_text = true;
            eprintln!("verified through UI Automation: focused value = {value:?}");
        }
        other => eprintln!("focused value after typing: {other:?}"),
    }
    if !verified_text && h.vision.ocr_available() {
        if let Ok((_img, ocr)) = h.vision.screenshot_with_ocr().await {
            let flat = ocr.text.replace(['\r', '\n'], " ");
            if flat.to_lowercase().contains("hello from the nexus") {
                verified_text = true;
                eprintln!("verified through OCR: the typed words are on screen");
            } else {
                eprintln!("OCR read on screen: {}", flat.chars().take(160).collect::<String>());
            }
        }
    }
    assert!(
        verified_text,
        "could not confirm the typed text through UI Automation or OCR; type reply: {}",
        typed.reply
    );

    // 4. Undo the typing (one edit) so Notepad closes without a save prompt.
    let undo = run_tool(&h, "press_keys", json!({"keys": "ctrl+z"})).await;
    eprintln!("undo reply: {}", undo.summary);
    tokio::time::sleep(Duration::from_millis(500)).await;

    // 5. Close through the task pipeline (a close always asks for confirmation).
    let closed = h.engine.run_turn(&convo, "Close notepad", None).await;
    eprintln!("close reply: {}", closed.reply.replace('\n', " | "));
    tokio::time::sleep(Duration::from_millis(600)).await;

    // If a "save changes" dialog appeared, answer it with "Don't save".
    if !notepad_windows().is_empty() {
        if let Ok(buttons) = h
            .vision
            .find(ElementQuery {
                name: Some("don't save".to_string()),
                role: Some("button".to_string()),
                include_text: false,
                all: false,
                limit: 5,
                ..Default::default()
            })
            .await
        {
            if let Some(btn) = buttons.first() {
                eprintln!("found save prompt button \"{}\", clicking it", btn.name);
                let _ = run_tool(&h, "click_element", json!({"query": "Don't save"})).await;
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
        }
    }

    let mut gone = false;
    for _ in 0..24 {
        if notepad_windows().is_empty() {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if !gone {
        force_cleanup_notepad(&h).await;
    }
    assert!(gone, "Notepad did not close; close reply: {}", closed.reply);

    h.finish().await;
}

/// Last-resort cleanup so a failed test never leaves Notepad on the desktop.
async fn force_cleanup_notepad(h: &Harness) {
    for w in notepad_windows() {
        let _ = run_tool(
            h,
            "window_action",
            json!({"title": w.title, "action": "close"}),
        )
        .await;
    }
    tokio::time::sleep(Duration::from_millis(700)).await;
    for w in notepad_windows() {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &w.process_id.to_string(), "/T", "/F"])
            .output();
    }
}
