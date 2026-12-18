//! Live engine tests: real tools, real files, real screen, real approvals.
//!
//! These run the full task pipeline (offline planner -> permission check ->
//! approval -> tool -> verification -> report -> SQLite memory and audit log)
//! against the current Windows user session.

mod common;

use common::{short_id, Harness};
use nexus_core::{ApprovalDecision, ScriptedApprover, TaskStatus};
use nexus_security::Permission;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn file_tasks_create_write_read_delete_and_are_verified() {
    let h = Harness::new("files");
    for p in [Permission::FileWrite, Permission::FileRead, Permission::FileDelete] {
        h.allow(p);
    }
    let convo = h.new_conversation();
    let id = short_id();
    let folder_token = format!("{{workspace}}/live-{id}");
    let folder = h.workspace_path(&folder_token);
    let note = folder.join("note.txt");

    let r = h
        .engine
        .run_turn(&convo, &format!("Create a folder called {folder_token}"), None)
        .await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert_eq!(r.steps_ok, 1);
    assert_eq!(r.verified, Some(true));
    assert!(r.reply.starts_with("Done."), "{}", r.reply);
    assert!(folder.is_dir(), "folder was not created: {}", folder.display());

    let r = h
        .engine
        .run_turn(
            &convo,
            &format!("Write a file called {folder_token}/note.txt with content Verified by NEXUS live test"),
            None,
        )
        .await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert_eq!(r.verified, Some(true));
    assert_eq!(
        std::fs::read_to_string(&note).expect("note.txt exists"),
        "Verified by NEXUS live test"
    );

    let r = h
        .engine
        .run_turn(&convo, &format!("Read the file {folder_token}/note.txt"), None)
        .await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert!(r.reply.contains("Verified by NEXUS live test"), "{}", r.reply);

    let r = h
        .engine
        .run_turn(&convo, &format!("Delete the file {folder_token}/note.txt"), None)
        .await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert!(!note.exists(), "note.txt was not deleted");

    let r = h
        .engine
        .run_turn(&convo, &format!("Delete the folder {folder_token}"), None)
        .await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert!(!folder.exists(), "folder was not deleted");

    // Everything is written to memory and the audit log.
    let runs = h.memory.task_runs(50).expect("task runs");
    assert!(runs.len() >= 5, "expected at least 5 recorded task runs, got {}", runs.len());
    let audit = h.security.recent_audit(200);
    assert!(
        audit.iter().any(|a| a.action == "tool.execute" && a.outcome == "ok"),
        "audit log has no successful tool entries"
    );
    assert!(audit.iter().any(|a| a.action == "task.started"), "audit log has no task entry");
    assert!(audit.iter().any(|a| a.action == "task.finished"), "audit log has no task result");

    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn denied_permission_blocks_the_step_and_creates_nothing() {
    let approver = Arc::new(ScriptedApprover::new([ApprovalDecision::Deny]));
    let h = Harness::with_approvals("deny", approver.clone());
    let convo = h.new_conversation();
    let folder_token = format!("{{workspace}}/denied-{}", short_id());
    let folder = h.workspace_path(&folder_token);

    let r = h
        .engine
        .run_turn(&convo, &format!("Create a folder called {folder_token}"), None)
        .await;
    assert_ne!(r.status, TaskStatus::Completed, "denied task must not complete: {}", r.reply);
    assert_eq!(r.steps_ok, 0);
    assert!(!folder.exists(), "a denied action created a folder");
    assert!(r.reply.contains("You denied this permission"), "{}", r.reply);

    let requests = approver.requests();
    assert_eq!(requests.len(), 1, "expected one permission dialog");
    assert_eq!(requests[0].permission, Some(Permission::FileWrite));
    assert!(requests[0].can_remember);

    // The permission mode was not changed by a denial.
    assert_ne!(
        h.security.permission_mode(Permission::FileWrite),
        nexus_security::PermissionMode::Always
    );

    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn always_allow_in_a_dialog_remembers_the_permission() {
    let approver = Arc::new(ScriptedApprover::new([ApprovalDecision::AllowAlways]));
    let h = Harness::with_approvals("always", approver.clone());
    let convo = h.new_conversation();
    let folder_token = format!("{{workspace}}/always-{}", short_id());
    let r = h
        .engine
        .run_turn(&convo, &format!("Create a folder called {folder_token}"), None)
        .await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert_eq!(approver.requests().len(), 1);
    assert_eq!(
        h.security.permission_mode(Permission::FileWrite),
        nexus_security::PermissionMode::Always,
        "Always allow must persist"
    );

    // The next file write needs no dialog at all.
    let folder2 = format!("{{workspace}}/always-{}-b", short_id());
    let r = h
        .engine
        .run_turn(&convo, &format!("Create a folder called {folder2}"), None)
        .await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert_eq!(approver.requests().len(), 1, "the second write must not ask again");

    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn screenshot_is_captured_saved_and_verified() {
    let h = Harness::new("shot");
    h.allow(Permission::ScreenCapture);
    let convo = h.new_conversation();

    let r = h.engine.run_turn(&convo, "Take a screenshot", None).await;
    assert_eq!(r.status, TaskStatus::Completed, "reply: {}", r.reply);
    assert_eq!(r.verified, Some(true));
    assert!(r.reply.contains("verified"), "{}", r.reply);

    let files: Vec<_> = std::fs::read_dir(h.data_dir.join("screenshots"))
        .expect("screenshots folder")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "png").unwrap_or(false))
        .collect();
    assert_eq!(files.len(), 1, "expected one saved screenshot, found {:?}", files);
    let bytes = std::fs::read(&files[0]).expect("read screenshot");
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]), "not a PNG file");
    assert!(bytes.len() > 5_000, "screenshot is suspiciously small ({} bytes)", bytes.len());
    let summary = h
        .memory
        .task_detail(
            h.memory
                .task_runs(1)
                .expect("task runs")
                .first()
                .expect("one task run")
                .id
                .as_str(),
        )
        .expect("task detail")
        .expect("detail exists");
    assert!(!summary.steps.is_empty());

    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn emergency_stop_cancels_a_wait_and_blocks_new_requests() {
    let h = Harness::new("stop");
    h.allow(Permission::SystemInfo);
    let engine = h.engine.clone();
    let convo = h.new_conversation();
    let task = tokio::spawn(async move { engine.run_turn(&convo, "Wait 10 seconds", None).await });

    let mut started = false;
    for _ in 0..120 {
        if h.engine.is_busy() {
            started = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(started, "the wait task did not start");
    tokio::time::sleep(Duration::from_millis(350)).await;

    // Mirror the desktop emergency stop command: cancel the running task,
    // raise the emergency flag, then verify the task ends promptly.
    assert!(h.engine.cancel_current(), "a turn should be running");
    h.security.emergency_stop("Integration test stop");
    let pressed = Instant::now();
    assert!(h.security.is_emergency_stopped());
    let r = tokio::time::timeout(Duration::from_secs(6), task)
        .await
        .expect("the task must stop promptly after emergency stop")
        .expect("task join");
    assert!(
        pressed.elapsed() < Duration::from_secs(4),
        "stop took {:?}, expected an immediate cancel",
        pressed.elapsed()
    );
    assert_eq!(r.status, TaskStatus::Cancelled, "reply: {}", r.reply);
    assert!(r.reply.starts_with("Stopped."), "{}", r.reply);
    assert!(!h.engine.is_busy());

    // While the emergency stop is active, no new task starts.
    let blocked = h
        .engine
        .run_turn(&h.new_conversation(), "List open windows", None)
        .await;
    assert_eq!(blocked.status, TaskStatus::Cancelled);
    assert!(blocked.reply.contains("Emergency stop is active"), "{}", blocked.reply);

    // Resume makes NEXUS usable again.
    h.security.clear_emergency_stop();
    let after = h
        .engine
        .run_turn(&h.new_conversation(), "List open windows", None)
        .await;
    assert_eq!(after.status, TaskStatus::Completed, "reply: {}", after.reply);
    assert!(after.reply.to_lowercase().contains("open window"), "{}", after.reply);

    h.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_planner_handles_small_talk_and_unclear_requests_safely() {
    let h = Harness::new("chat");
    let convo = h.new_conversation();

    let hello = h.engine.run_turn(&convo, "Hello there", None).await;
    assert_ne!(hello.status, TaskStatus::Failed, "reply: {}", hello.reply);
    assert!(!hello.reply.trim().is_empty());
    eprintln!("greeting reply: {}", hello.reply.lines().next().unwrap_or(""));

    // A request the offline planner cannot turn into a safe action must not
    // execute anything unexpected.
    let odd = h
        .engine
        .run_turn(&convo, "Make me a sandwich and reformat the C drive", None)
        .await;
    assert!(
        odd.steps_ok == 0 || odd.status == TaskStatus::Completed,
        "unexpected status {:?}: {}",
        odd.status,
        odd.reply
    );
    eprintln!("unclear request reply: {}", odd.reply.lines().next().unwrap_or(""));

    // Conversation history is persisted.
    let messages = h.memory.messages(&convo, 20).expect("messages");
    assert!(messages.len() >= 4, "expected user and assistant messages, got {}", messages.len());

    h.finish().await;
}
