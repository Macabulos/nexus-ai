use nexus_database::{Database, NewAudit, NewStep};

#[test]
fn opens_in_memory_and_reports_schema_version() {
    let db = Database::open_in_memory().expect("open");
    assert_eq!(db.schema_version().unwrap(), 1);
}

#[test]
fn opens_file_database_and_persists_between_handles() {
    let dir = std::env::temp_dir().join(format!("nexus-db-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("nested").join("nexus.db");
    {
        let db = Database::open(&path).expect("open file");
        db.set_setting("theme", "dark").unwrap();
        db.ensure_conversation("c1", "First chat").unwrap();
        db.add_message("c1", "user", "hello", None).unwrap();
    }
    let db = Database::open(&path).expect("reopen file");
    assert_eq!(db.get_setting("theme").unwrap().as_deref(), Some("dark"));
    let msgs = db.list_messages("c1", 10).unwrap();
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].content, "hello");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conversations_and_messages_are_ordered_and_limited() {
    let db = Database::open_in_memory().unwrap();
    db.ensure_conversation("c1", "Chat one").unwrap();
    db.ensure_conversation("c2", "Chat two").unwrap();
    assert!(!db.ensure_conversation("c1", "Again").unwrap());
    for i in 0..5 {
        db.add_message("c1", "user", &format!("m{i}"), None).unwrap();
    }
    let last3 = db.list_messages("c1", 3).unwrap();
    assert_eq!(last3.len(), 3);
    assert_eq!(last3[0].content, "m2");
    assert_eq!(last3[2].content, "m4");

    let convs = db.list_conversations().unwrap();
    assert_eq!(convs.len(), 2);
    let c1 = convs.iter().find(|c| c.id == "c1").unwrap();
    assert_eq!(c1.message_count, 5);
    // c1 was touched last, so it sorts first.
    assert_eq!(convs[0].id, "c1");
}

#[test]
fn deleting_conversation_cascades_messages() {
    let db = Database::open_in_memory().unwrap();
    db.ensure_conversation("c1", "Chat").unwrap();
    db.add_message("c1", "user", "hi", None).unwrap();
    assert!(db.delete_conversation("c1").unwrap());
    let stats = db.stats().unwrap();
    assert_eq!(stats.conversations, 0);
    assert_eq!(stats.messages, 0);
}

#[test]
fn task_run_and_steps_roundtrip() {
    let db = Database::open_in_memory().unwrap();
    db.insert_task_run("t1", Some("c1"), "Open notepad", "Open notepad", "running", Some("{}"))
        .unwrap();
    let step_id = db
        .insert_step(&NewStep {
            task_id: "t1",
            idx: 0,
            tool: "launch_app",
            description: "Open Notepad",
            args: Some("{\"app\":\"notepad\"}"),
        })
        .unwrap();
    db.finish_step(step_id, "completed", Some(true), Some("Opened Notepad"), None, 1)
        .unwrap();
    db.finish_task_run("t1", "completed", Some("Done"), None).unwrap();

    let detail = db.get_task_detail("t1").unwrap().expect("task exists");
    assert_eq!(detail.run.status, "completed");
    assert_eq!(detail.steps.len(), 1);
    assert_eq!(detail.steps[0].verified, Some(true));
    assert_eq!(detail.steps[0].tool, "launch_app");

    let runs = db.list_task_runs(10).unwrap();
    assert_eq!(runs.len(), 1);
}

#[test]
fn preferences_are_upserted_and_deleted() {
    let db = Database::open_in_memory().unwrap();
    db.set_preference("tone", "short", Some("user asked"), true).unwrap();
    db.set_preference("tone", "friendly", None, true).unwrap();
    let prefs = db.list_preferences().unwrap();
    assert_eq!(prefs.len(), 1);
    assert_eq!(prefs[0].value, "friendly");
    assert!(db.delete_preference("tone").unwrap());
    assert!(db.list_preferences().unwrap().is_empty());
}

#[test]
fn audit_log_is_newest_first() {
    let db = Database::open_in_memory().unwrap();
    db.add_audit(&NewAudit {
        actor: "user",
        action: "permission.granted",
        target: Some("screen_capture"),
        outcome: "allow",
        detail: None,
    })
    .unwrap();
    db.add_audit(&NewAudit {
        actor: "agent",
        action: "tool.execute",
        target: Some("screenshot"),
        outcome: "ok",
        detail: Some("took screenshot"),
    })
    .unwrap();
    let log = db.list_audit(10).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].action, "tool.execute");
    assert_eq!(log[1].action, "permission.granted");
}

#[test]
fn wipe_memory_keeps_settings_but_clears_user_data() {
    let db = Database::open_in_memory().unwrap();
    db.set_setting("k", "v").unwrap();
    db.ensure_conversation("c1", "Chat").unwrap();
    db.add_message("c1", "user", "hello", None).unwrap();
    db.set_preference("p", "v", None, true).unwrap();
    db.insert_task_run("t1", None, "t", "i", "completed", None).unwrap();
    db.add_audit(&NewAudit {
        actor: "user",
        action: "a",
        target: None,
        outcome: "ok",
        detail: None,
    })
    .unwrap();

    db.wipe_memory().unwrap();
    let stats = db.stats().unwrap();
    assert_eq!(stats.conversations, 0);
    assert_eq!(stats.messages, 0);
    assert_eq!(stats.task_runs, 0);
    assert_eq!(stats.preferences, 0);
    // Audit log and settings survive a memory wipe.
    assert_eq!(stats.audit_entries, 1);
    assert_eq!(db.get_setting("k").unwrap().as_deref(), Some("v"));

    db.wipe_all().unwrap();
    let stats = db.stats().unwrap();
    assert_eq!(stats.audit_entries, 0);
    assert!(db.all_settings().unwrap().is_empty());
}

#[test]
fn allowlists_and_permissions_roundtrip() {
    let db = Database::open_in_memory().unwrap();
    db.add_app_allowlist("notepad", "Notepad", Some("C:\\Windows\\System32\\notepad.exe"))
        .unwrap();
    assert_eq!(db.list_app_allowlist().unwrap().len(), 1);
    assert!(db.remove_app_allowlist("notepad").unwrap());
    assert!(db.list_app_allowlist().unwrap().is_empty());

    db.add_domain_allowlist("example.com").unwrap();
    db.add_domain_allowlist("example.com").unwrap(); // idempotent
    assert_eq!(db.list_domain_allowlist().unwrap(), vec!["example.com".to_string()]);
    assert!(db.remove_domain_allowlist("example.com").unwrap());

    db.set_permission("screen_capture", true, "always").unwrap();
    let perms = db.list_permissions().unwrap();
    assert_eq!(perms.len(), 1);
    assert!(perms[0].granted);
    assert_eq!(perms[0].mode, "always");
}
