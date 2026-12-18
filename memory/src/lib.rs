//! Memory for NEXUS: conversation history, user-approved preferences, task
//! summaries, export and wipe. All data is local (SQLite).

use nexus_database::{
    ConversationRecord, Database, DbResult, MessageRecord, PreferenceRecord, TaskDetail, TaskRunRecord,
};
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;

/// Data given to the AI planner as context for one turn.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ContextBundle {
    /// Recent messages in the current conversation, oldest first.
    pub conversation: Vec<MessageRecord>,
    /// Preferences the user approved.
    pub preferences: Vec<PreferenceRecord>,
    /// Titles of the most recent tasks.
    pub recent_tasks: Vec<TaskRunRecord>,
}

#[derive(Clone)]
pub struct MemoryStore {
    db: Arc<Database>,
}

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Turn the first instruction into a short conversation title.
pub fn derive_title(instruction: &str) -> String {
    let single = instruction.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.is_empty() {
        return "New conversation".to_string();
    }
    let mut title: String = single.chars().take(48).collect();
    if single.chars().count() > 48 {
        title.push('…');
    }
    title
}

impl MemoryStore {
    pub fn new(db: Arc<Database>) -> Self {
        Self { db }
    }

    pub fn db(&self) -> &Arc<Database> {
        &self.db
    }

    // -- conversations -----------------------------------------------------

    /// Create the conversation if needed and return its id. New conversations
    /// get a title from the first instruction.
    pub fn ensure_conversation(&self, id: &str, instruction: &str) -> DbResult<()> {
        self.db.ensure_conversation(id, &derive_title(instruction))?;
        Ok(())
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> DbResult<()> {
        let title = title.trim();
        if title.is_empty() {
            return Ok(());
        }
        let short: String = title.chars().take(60).collect();
        self.db.update_conversation_title(id, &short)
    }

    pub fn conversations(&self) -> DbResult<Vec<ConversationRecord>> {
        self.db.list_conversations()
    }

    pub fn conversation(&self, id: &str) -> DbResult<Option<ConversationRecord>> {
        self.db.get_conversation(id)
    }

    pub fn delete_conversation(&self, id: &str) -> DbResult<bool> {
        self.db.delete_conversation(id)
    }

    // -- messages ----------------------------------------------------------

    pub fn append_message(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        metadata: Option<&str>,
    ) -> DbResult<i64> {
        self.db.add_message(conversation_id, role, content, metadata)
    }

    pub fn messages(&self, conversation_id: &str, limit: usize) -> DbResult<Vec<MessageRecord>> {
        self.db.list_messages(conversation_id, limit)
    }

    // -- preferences -------------------------------------------------------

    /// Store a preference the user approved. The key is a stable identifier
    /// such as `tone` or `note.1a2b3c4d`.
    pub fn set_preference(&self, key: &str, value: &str, reason: Option<&str>) -> DbResult<()> {
        self.db.set_preference(key, value, reason, true)
    }

    /// Remember a free-form note. The user must confirm the save first.
    pub fn remember(&self, text: &str) -> DbResult<PreferenceRecord> {
        let text = text.trim();
        let key = format!("note.{:08x}", fnv1a(&text.to_lowercase()) as u32);
        self.db.set_preference(
            &key,
            text,
            Some("Saved because the user asked NEXUS to remember it."),
            true,
        )?;
        Ok(self
            .db
            .list_preferences()?
            .into_iter()
            .find(|p| p.key == key)
            .expect("preference was just written"))
    }

    pub fn preferences(&self) -> DbResult<Vec<PreferenceRecord>> {
        self.db.list_preferences()
    }

    pub fn delete_preference(&self, key: &str) -> DbResult<bool> {
        self.db.delete_preference(key)
    }

    // -- tasks -------------------------------------------------------------

    pub fn task_runs(&self, limit: usize) -> DbResult<Vec<TaskRunRecord>> {
        self.db.list_task_runs(limit)
    }

    pub fn task_detail(&self, id: &str) -> DbResult<Option<TaskDetail>> {
        self.db.get_task_detail(id)
    }

    // -- context -----------------------------------------------------------

    /// Build the context for one model call.
    pub fn build_context(&self, conversation_id: &str, max_messages: usize) -> DbResult<ContextBundle> {
        Ok(ContextBundle {
            conversation: self.db.list_messages(conversation_id, max_messages)?,
            preferences: self.db.list_preferences()?,
            recent_tasks: self.db.list_task_runs(8)?,
        })
    }

    // -- export / wipe -----------------------------------------------------

    /// Export all user data as pretty JSON. Settings (which can hold an API
    /// key) and the audit log are not included.
    pub fn export_json(&self) -> DbResult<String> {
        let mut conversations = Vec::new();
        for conv in self.db.list_conversations()? {
            let messages = self.db.list_messages(&conv.id, 100_000)?;
            conversations.push(serde_json::json!({
                "id": conv.id,
                "title": conv.title,
                "created_at": conv.created_at,
                "updated_at": conv.updated_at,
                "messages": messages.iter().map(|m| serde_json::json!({
                    "role": m.role,
                    "content": m.content,
                    "metadata": m.metadata,
                    "created_at": m.created_at,
                })).collect::<Vec<_>>(),
            }));
        }
        let mut tasks = Vec::new();
        for run in self.db.list_task_runs(100_000)? {
            let steps = self.db.get_task_detail(&run.id)?.map(|d| d.steps).unwrap_or_default();
            tasks.push(serde_json::json!({
                "id": run.id,
                "conversation_id": run.conversation_id,
                "title": run.title,
                "instruction": run.instruction,
                "status": run.status,
                "summary": run.summary,
                "error": run.error,
                "created_at": run.created_at,
                "finished_at": run.finished_at,
                "steps": steps.iter().map(|s| serde_json::json!({
                    "index": s.idx,
                    "tool": s.tool,
                    "description": s.description,
                    "args": s.args,
                    "status": s.status,
                    "verified": s.verified,
                    "output": s.output,
                    "error": s.error,
                    "attempts": s.attempts,
                })).collect::<Vec<_>>(),
            }));
        }
        let export = serde_json::json!({
            "application": "NEXUS AI",
            "format": "nexus-memory-export",
            "version": 1,
            "exported_at": chrono::Utc::now().to_rfc3339(),
            "conversations": conversations,
            "preferences": self.db.list_preferences()?.iter().map(|p| serde_json::json!({
                "key": p.key,
                "value": p.value,
                "reason": p.reason,
                "created_at": p.created_at,
                "updated_at": p.updated_at,
            })).collect::<Vec<_>>(),
            "tasks": tasks,
        });
        Ok(serde_json::to_string_pretty(&export)?)
    }

    pub fn export_to_file(&self, path: impl AsRef<Path>) -> DbResult<()> {
        let json = self.export_json()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(path, json)?;
        Ok(())
    }

    /// Delete conversations, preferences and task history. Keeps settings,
    /// permissions, allowlists and the audit log.
    pub fn wipe_memory(&self) -> DbResult<()> {
        self.db.wipe_memory()
    }

    /// Delete everything NEXUS stores, including settings and audit log.
    pub fn wipe_all(&self) -> DbResult<()> {
        self.db.wipe_all()
    }

    pub fn stats(&self) -> DbResult<nexus_database::DbStats> {
        self.db.stats()
    }
}
