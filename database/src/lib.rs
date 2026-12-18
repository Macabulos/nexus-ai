//! Local SQLite storage for NEXUS.
//!
//! The database is a plain SQLite file inside the NEXUS app-data folder.
//! Nothing in this crate talks to the network. All data stays on this PC
//! unless the user exports it.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("data format error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type DbResult<T> = Result<T, DbError>;

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS conversations (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    metadata TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_messages_conversation ON messages(conversation_id, id);
CREATE TABLE IF NOT EXISTS preferences (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    reason TEXT,
    approved INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS task_runs (
    id TEXT PRIMARY KEY,
    conversation_id TEXT,
    title TEXT NOT NULL,
    instruction TEXT NOT NULL,
    status TEXT NOT NULL,
    plan TEXT,
    summary TEXT,
    error TEXT,
    created_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_task_runs_created ON task_runs(created_at);
CREATE TABLE IF NOT EXISTS task_steps (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id TEXT NOT NULL REFERENCES task_runs(id) ON DELETE CASCADE,
    idx INTEGER NOT NULL,
    tool TEXT NOT NULL,
    description TEXT NOT NULL,
    args TEXT,
    status TEXT NOT NULL,
    verified INTEGER,
    output TEXT,
    error TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    started_at TEXT,
    finished_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_task_steps_task ON task_steps(task_id, idx);
CREATE TABLE IF NOT EXISTS permissions (
    id TEXT PRIMARY KEY,
    granted INTEGER NOT NULL,
    mode TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS app_allowlist (
    app_key TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    path TEXT,
    added_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS domain_allowlist (
    domain TEXT PRIMARY KEY,
    added_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT,
    outcome TEXT NOT NULL,
    detail TEXT
);
CREATE INDEX IF NOT EXISTS idx_audit_ts ON audit_log(id);
"#;

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRecord {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageRecord {
    pub id: i64,
    pub conversation_id: String,
    pub role: String,
    pub content: String,
    pub metadata: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreferenceRecord {
    pub key: String,
    pub value: String,
    pub reason: Option<String>,
    pub approved: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRunRecord {
    pub id: String,
    pub conversation_id: Option<String>,
    pub title: String,
    pub instruction: String,
    pub status: String,
    pub plan: Option<String>,
    pub summary: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskStepRecord {
    pub id: i64,
    pub task_id: String,
    pub idx: i64,
    pub tool: String,
    pub description: String,
    pub args: Option<String>,
    pub status: String,
    pub verified: Option<bool>,
    pub output: Option<String>,
    pub error: Option<String>,
    pub attempts: i64,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskDetail {
    pub run: TaskRunRecord,
    pub steps: Vec<TaskStepRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionRecord {
    pub id: String,
    pub granted: bool,
    pub mode: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAllowlistRecord {
    pub app_key: String,
    pub display_name: String,
    pub path: Option<String>,
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: i64,
    pub ts: String,
    pub actor: String,
    pub action: String,
    pub target: Option<String>,
    pub outcome: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DbStats {
    pub conversations: i64,
    pub messages: i64,
    pub task_runs: i64,
    pub preferences: i64,
    pub audit_entries: i64,
}

/// New audit entry to insert.
#[derive(Debug, Clone)]
pub struct NewAudit<'a> {
    pub actor: &'a str,
    pub action: &'a str,
    pub target: Option<&'a str>,
    pub outcome: &'a str,
    pub detail: Option<&'a str>,
}

/// New task step row.
#[derive(Debug, Clone)]
pub struct NewStep<'a> {
    pub task_id: &'a str,
    pub idx: i64,
    pub tool: &'a str,
    pub description: &'a str,
    pub args: Option<&'a str>,
}

// ---------------------------------------------------------------------------
// Database
// ---------------------------------------------------------------------------

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    /// Open (or create) the SQLite file at `path`.
    pub fn open(path: impl AsRef<Path>) -> DbResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// In-memory database for tests and ephemeral use.
    pub fn open_in_memory() -> DbResult<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> DbResult<Self> {
        conn.busy_timeout(Duration::from_secs(5))?;
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < SCHEMA_VERSION {
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        match self.conn.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn schema_version(&self) -> DbResult<i64> {
        let conn = self.lock();
        Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    // -- settings ----------------------------------------------------------

    pub fn set_setting(&self, key: &str, value: &str) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO settings(key, value, updated_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, now()],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> DbResult<Option<String>> {
        let conn = self.lock();
        Ok(conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn all_settings(&self) -> DbResult<HashMap<String, String>> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut map = HashMap::new();
        for row in rows {
            let (k, v) = row?;
            map.insert(k, v);
        }
        Ok(map)
    }

    pub fn delete_setting(&self, key: &str) -> DbResult<()> {
        let conn = self.lock();
        conn.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    // -- conversations -----------------------------------------------------

    /// Insert a conversation if it does not exist. Returns true when created.
    pub fn ensure_conversation(&self, id: &str, title: &str) -> DbResult<bool> {
        let conn = self.lock();
        let ts = now();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO conversations(id, title, created_at, updated_at) VALUES(?1, ?2, ?3, ?3)",
            params![id, title, ts],
        )?;
        Ok(changed > 0)
    }

    pub fn update_conversation_title(&self, id: &str, title: &str) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE conversations SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, title, now()],
        )?;
        Ok(())
    }

    pub fn touch_conversation(&self, id: &str) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE conversations SET updated_at = ?2 WHERE id = ?1",
            params![id, now()],
        )?;
        Ok(())
    }

    pub fn list_conversations(&self) -> DbResult<Vec<ConversationRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT c.id, c.title, c.created_at, c.updated_at,
                    (SELECT COUNT(*) FROM messages m WHERE m.conversation_id = c.id)
             FROM conversations c ORDER BY c.updated_at DESC, c.rowid DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ConversationRecord {
                id: r.get(0)?,
                title: r.get(1)?,
                created_at: r.get(2)?,
                updated_at: r.get(3)?,
                message_count: r.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_conversation(&self, id: &str) -> DbResult<Option<ConversationRecord>> {
        let conn = self.lock();
        Ok(conn
            .query_row(
                "SELECT c.id, c.title, c.created_at, c.updated_at,
                        (SELECT COUNT(*) FROM messages m WHERE m.conversation_id = c.id)
                 FROM conversations c WHERE c.id = ?1",
                params![id],
                |r| {
                    Ok(ConversationRecord {
                        id: r.get(0)?,
                        title: r.get(1)?,
                        created_at: r.get(2)?,
                        updated_at: r.get(3)?,
                        message_count: r.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn delete_conversation(&self, id: &str) -> DbResult<bool> {
        let conn = self.lock();
        let n = conn.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }

    pub fn delete_all_conversations(&self) -> DbResult<()> {
        let conn = self.lock();
        conn.execute("DELETE FROM conversations", [])?;
        Ok(())
    }

    // -- messages ----------------------------------------------------------

    pub fn add_message(
        &self,
        conversation_id: &str,
        role: &str,
        content: &str,
        metadata: Option<&str>,
    ) -> DbResult<i64> {
        let conn = self.lock();
        let ts = now();
        conn.execute(
            "INSERT INTO messages(conversation_id, role, content, metadata, created_at) VALUES(?1, ?2, ?3, ?4, ?5)",
            params![conversation_id, role, content, metadata, ts],
        )?;
        let id = conn.last_insert_rowid();
        conn.execute(
            "UPDATE conversations SET updated_at = ?2 WHERE id = ?1",
            params![conversation_id, ts],
        )?;
        Ok(id)
    }

    /// Last `limit` messages of a conversation, oldest first.
    pub fn list_messages(&self, conversation_id: &str, limit: usize) -> DbResult<Vec<MessageRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, role, content, metadata, created_at FROM (
                 SELECT id, conversation_id, role, content, metadata, created_at
                 FROM messages WHERE conversation_id = ?1 ORDER BY id DESC LIMIT ?2
             ) ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![conversation_id, limit as i64], |r| {
            Ok(MessageRecord {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                role: r.get(2)?,
                content: r.get(3)?,
                metadata: r.get(4)?,
                created_at: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // -- preferences -------------------------------------------------------

    pub fn set_preference(
        &self,
        key: &str,
        value: &str,
        reason: Option<&str>,
        approved: bool,
    ) -> DbResult<()> {
        let conn = self.lock();
        let ts = now();
        conn.execute(
            "INSERT INTO preferences(key, value, reason, approved, created_at, updated_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, reason = excluded.reason,
                 approved = excluded.approved, updated_at = excluded.updated_at",
            params![key, value, reason, approved as i64, ts],
        )?;
        Ok(())
    }

    pub fn list_preferences(&self) -> DbResult<Vec<PreferenceRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT key, value, reason, approved, created_at, updated_at FROM preferences ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PreferenceRecord {
                key: r.get(0)?,
                value: r.get(1)?,
                reason: r.get(2)?,
                approved: r.get::<_, i64>(3)? != 0,
                created_at: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_preference(&self, key: &str) -> DbResult<bool> {
        let conn = self.lock();
        let n = conn.execute("DELETE FROM preferences WHERE key = ?1", params![key])?;
        Ok(n > 0)
    }

    // -- task runs ---------------------------------------------------------

    pub fn insert_task_run(
        &self,
        id: &str,
        conversation_id: Option<&str>,
        title: &str,
        instruction: &str,
        status: &str,
        plan: Option<&str>,
    ) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO task_runs(id, conversation_id, title, instruction, status, plan, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, conversation_id, title, instruction, status, plan, now()],
        )?;
        Ok(())
    }

    pub fn update_task_plan(&self, id: &str, plan: &str) -> DbResult<()> {
        let conn = self.lock();
        conn.execute("UPDATE task_runs SET plan = ?2 WHERE id = ?1", params![id, plan])?;
        Ok(())
    }

    pub fn finish_task_run(
        &self,
        id: &str,
        status: &str,
        summary: Option<&str>,
        error: Option<&str>,
    ) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE task_runs SET status = ?2, summary = ?3, error = ?4, finished_at = ?5 WHERE id = ?1",
            params![id, status, summary, error, now()],
        )?;
        Ok(())
    }

    fn map_task_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRunRecord> {
        Ok(TaskRunRecord {
            id: r.get(0)?,
            conversation_id: r.get(1)?,
            title: r.get(2)?,
            instruction: r.get(3)?,
            status: r.get(4)?,
            plan: r.get(5)?,
            summary: r.get(6)?,
            error: r.get(7)?,
            created_at: r.get(8)?,
            finished_at: r.get(9)?,
        })
    }

    pub fn list_task_runs(&self, limit: usize) -> DbResult<Vec<TaskRunRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, title, instruction, status, plan, summary, error, created_at, finished_at
             FROM task_runs ORDER BY created_at DESC, rowid DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], Self::map_task_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_task_detail(&self, id: &str) -> DbResult<Option<TaskDetail>> {
        let conn = self.lock();
        let run = conn
            .query_row(
                "SELECT id, conversation_id, title, instruction, status, plan, summary, error, created_at, finished_at
                 FROM task_runs WHERE id = ?1",
                params![id],
                Self::map_task_row,
            )
            .optional()?;
        let Some(run) = run else {
            return Ok(None);
        };
        let mut stmt = conn.prepare(
            "SELECT id, task_id, idx, tool, description, args, status, verified, output, error, attempts, started_at, finished_at
             FROM task_steps WHERE task_id = ?1 ORDER BY idx ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok(TaskStepRecord {
                id: r.get(0)?,
                task_id: r.get(1)?,
                idx: r.get(2)?,
                tool: r.get(3)?,
                description: r.get(4)?,
                args: r.get(5)?,
                status: r.get(6)?,
                verified: r.get::<_, Option<i64>>(7)?.map(|v| v != 0),
                output: r.get(8)?,
                error: r.get(9)?,
                attempts: r.get(10)?,
                started_at: r.get(11)?,
                finished_at: r.get(12)?,
            })
        })?;
        let mut steps = Vec::new();
        for row in rows {
            steps.push(row?);
        }
        Ok(Some(TaskDetail { run, steps }))
    }

    // -- task steps --------------------------------------------------------

    pub fn insert_step(&self, step: &NewStep<'_>) -> DbResult<i64> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO task_steps(task_id, idx, tool, description, args, status, started_at)
             VALUES(?1, ?2, ?3, ?4, ?5, 'running', ?6)",
            params![step.task_id, step.idx, step.tool, step.description, step.args, now()],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn finish_step(
        &self,
        id: i64,
        status: &str,
        verified: Option<bool>,
        output: Option<&str>,
        error: Option<&str>,
        attempts: i64,
    ) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE task_steps SET status = ?2, verified = ?3, output = ?4, error = ?5, attempts = ?6, finished_at = ?7 WHERE id = ?1",
            params![id, status, verified.map(|v| v as i64), output, error, attempts, now()],
        )?;
        Ok(())
    }

    // -- permissions -------------------------------------------------------

    pub fn set_permission(&self, id: &str, granted: bool, mode: &str) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO permissions(id, granted, mode, updated_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET granted = excluded.granted, mode = excluded.mode, updated_at = excluded.updated_at",
            params![id, granted as i64, mode, now()],
        )?;
        Ok(())
    }

    pub fn list_permissions(&self) -> DbResult<Vec<PermissionRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT id, granted, mode, updated_at FROM permissions")?;
        let rows = stmt.query_map([], |r| {
            Ok(PermissionRecord {
                id: r.get(0)?,
                granted: r.get::<_, i64>(1)? != 0,
                mode: r.get(2)?,
                updated_at: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // -- allowlists --------------------------------------------------------

    pub fn add_app_allowlist(&self, app_key: &str, display_name: &str, path: Option<&str>) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO app_allowlist(app_key, display_name, path, added_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(app_key) DO UPDATE SET display_name = excluded.display_name, path = excluded.path",
            params![app_key, display_name, path, now()],
        )?;
        Ok(())
    }

    pub fn list_app_allowlist(&self) -> DbResult<Vec<AppAllowlistRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT app_key, display_name, path, added_at FROM app_allowlist ORDER BY display_name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AppAllowlistRecord {
                app_key: r.get(0)?,
                display_name: r.get(1)?,
                path: r.get(2)?,
                added_at: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn remove_app_allowlist(&self, app_key: &str) -> DbResult<bool> {
        let conn = self.lock();
        Ok(conn.execute("DELETE FROM app_allowlist WHERE app_key = ?1", params![app_key])? > 0)
    }

    pub fn add_domain_allowlist(&self, domain: &str) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT OR IGNORE INTO domain_allowlist(domain, added_at) VALUES(?1, ?2)",
            params![domain, now()],
        )?;
        Ok(())
    }

    pub fn list_domain_allowlist(&self) -> DbResult<Vec<String>> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT domain FROM domain_allowlist ORDER BY domain")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn remove_domain_allowlist(&self, domain: &str) -> DbResult<bool> {
        let conn = self.lock();
        Ok(conn.execute("DELETE FROM domain_allowlist WHERE domain = ?1", params![domain])? > 0)
    }

    // -- audit log ---------------------------------------------------------

    pub fn add_audit(&self, entry: &NewAudit<'_>) -> DbResult<i64> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO audit_log(ts, actor, action, target, outcome, detail) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
            params![now(), entry.actor, entry.action, entry.target, entry.outcome, entry.detail],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_audit(&self, limit: usize) -> DbResult<Vec<AuditRecord>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, ts, actor, action, target, outcome, detail FROM audit_log ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(AuditRecord {
                id: r.get(0)?,
                ts: r.get(1)?,
                actor: r.get(2)?,
                action: r.get(3)?,
                target: r.get(4)?,
                outcome: r.get(5)?,
                detail: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // -- maintenance -------------------------------------------------------

    /// Delete conversations, messages, preferences and task history. Keeps
    /// settings, permissions, allowlists and the audit log.
    pub fn wipe_memory(&self) -> DbResult<()> {
        let conn = self.lock();
        conn.execute_batch(
            "DELETE FROM conversations; DELETE FROM preferences; DELETE FROM task_runs;",
        )?;
        Ok(())
    }

    /// Reset everything that NEXUS stores, including settings and audit log.
    pub fn wipe_all(&self) -> DbResult<()> {
        let conn = self.lock();
        conn.execute_batch(
            "DELETE FROM conversations; DELETE FROM preferences; DELETE FROM task_runs;
             DELETE FROM permissions; DELETE FROM app_allowlist; DELETE FROM domain_allowlist;
             DELETE FROM audit_log; DELETE FROM settings;",
        )?;
        Ok(())
    }

    pub fn stats(&self) -> DbResult<DbStats> {
        let conn = self.lock();
        let count = |table: &str| -> rusqlite::Result<i64> {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        };
        Ok(DbStats {
            conversations: count("conversations")?,
            messages: count("messages")?,
            task_runs: count("task_runs")?,
            preferences: count("preferences")?,
            audit_entries: count("audit_log")?,
        })
    }
}
