use nexus_database::Database;
use nexus_memory::{derive_title, MemoryStore};
use std::sync::Arc;

fn store() -> MemoryStore {
    MemoryStore::new(Arc::new(Database::open_in_memory().unwrap()))
}

#[test]
fn conversation_title_comes_from_first_instruction() {
    assert_eq!(derive_title("  Open   Notepad  "), "Open Notepad");
    assert_eq!(derive_title(""), "New conversation");
    let long = "a".repeat(80);
    let title = derive_title(&long);
    assert_eq!(title.chars().count(), 49);
    assert!(title.ends_with('…'));
}

#[test]
fn conversation_and_messages_flow() {
    let mem = store();
    mem.ensure_conversation("c1", "Open Notepad and type hello").unwrap();
    let id = mem.append_message("c1", "user", "Open Notepad and type hello", None).unwrap();
    assert!(id > 0);
    mem.append_message("c1", "assistant", "Done.", Some("{\"task_id\":\"t1\"}")).unwrap();
    // Calling ensure again must not change the title.
    mem.ensure_conversation("c1", "Something else").unwrap();

    let conv = mem.conversation("c1").unwrap().unwrap();
    assert_eq!(conv.title, "Open Notepad and type hello");
    assert_eq!(conv.message_count, 2);
    let msgs = mem.messages("c1", 10).unwrap();
    assert_eq!(msgs[0].role, "user");
    assert_eq!(msgs[1].role, "assistant");
    assert_eq!(msgs[1].metadata.as_deref(), Some("{\"task_id\":\"t1\"}"));

    mem.rename_conversation("c1", "Renamed chat").unwrap();
    assert_eq!(mem.conversation("c1").unwrap().unwrap().title, "Renamed chat");
    assert!(mem.delete_conversation("c1").unwrap());
    assert!(mem.conversation("c1").unwrap().is_none());
}

#[test]
fn remember_stores_approved_preference_with_stable_key() {
    let mem = store();
    let p = mem.remember("I prefer short answers").unwrap();
    assert!(p.key.starts_with("note."));
    assert!(p.approved);
    assert_eq!(p.value, "I prefer short answers");
    // Same text, same key (no duplicates).
    let p2 = mem.remember("I prefer short answers").unwrap();
    assert_eq!(p.key, p2.key);
    assert_eq!(mem.preferences().unwrap().len(), 1);

    mem.set_preference("tone", "short", Some("user choice")).unwrap();
    assert_eq!(mem.preferences().unwrap().len(), 2);
    assert!(mem.delete_preference(&p.key).unwrap());
    assert_eq!(mem.preferences().unwrap().len(), 1);
}

#[test]
fn context_bundle_has_recent_messages_preferences_and_tasks() {
    let mem = store();
    mem.ensure_conversation("c1", "hello").unwrap();
    for i in 0..6 {
        mem.append_message("c1", "user", &format!("m{i}"), None).unwrap();
    }
    mem.set_preference("tone", "short", None).unwrap();
    mem.db()
        .insert_task_run("t1", Some("c1"), "Take screenshot", "Take a screenshot", "completed", None)
        .unwrap();
    let ctx = mem.build_context("c1", 3).unwrap();
    assert_eq!(ctx.conversation.len(), 3);
    assert_eq!(ctx.conversation[0].content, "m3");
    assert_eq!(ctx.preferences.len(), 1);
    assert_eq!(ctx.recent_tasks.len(), 1);
    assert_eq!(ctx.recent_tasks[0].title, "Take screenshot");
}

#[test]
fn export_contains_user_data_but_never_api_keys() {
    let mem = store();
    mem.db().set_setting("provider.api_key", "sk-secret-value").unwrap();
    mem.ensure_conversation("c1", "Hello").unwrap();
    mem.append_message("c1", "user", "Hello", None).unwrap();
    mem.set_preference("tone", "short", None).unwrap();
    mem.db()
        .insert_task_run("t1", Some("c1"), "Task", "Do a thing", "completed", Some("{\"steps\":[]}"))
        .unwrap();

    let json = mem.export_json().unwrap();
    assert!(json.contains("nexus-memory-export"));
    assert!(json.contains("Hello"));
    assert!(json.contains("tone"));
    assert!(json.contains("Do a thing"));
    assert!(!json.contains("sk-secret-value"), "API key must not be exported");

    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed["conversations"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["tasks"].as_array().unwrap().len(), 1);
}

#[test]
fn export_to_file_and_wipe() {
    let mem = store();
    mem.ensure_conversation("c1", "Hello").unwrap();
    mem.append_message("c1", "user", "Hello", None).unwrap();
    let dir = std::env::temp_dir().join(format!("nexus-mem-{}", std::process::id()));
    let path = dir.join("export.json");
    mem.export_to_file(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"application\": \"NEXUS AI\""));
    let _ = std::fs::remove_dir_all(&dir);

    mem.wipe_memory().unwrap();
    let stats = mem.stats().unwrap();
    assert_eq!(stats.conversations, 0);
    assert_eq!(stats.messages, 0);
}
