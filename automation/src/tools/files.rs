//! File tools. Every path goes through the security path policy first.

use super::{invalid, opt_bool, opt_str, opt_u64, req_str, schema, short, spec};
use async_trait::async_trait;
use nexus_core::{ConfirmRequest, Tool, ToolContext, ToolOutcome, ToolSpec};
use nexus_security::Permission;
use serde_json::{json, Value};

fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

// ---------------------------------------------------------------------------
// list_files
// ---------------------------------------------------------------------------

pub struct ListFilesTool;

#[async_trait]
impl Tool for ListFilesTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "list_files",
            "List the files and folders in a folder. Allowed roots: Desktop, Documents, Downloads, Pictures, Videos, Music and the NEXUS workspace. Paths may use {desktop}, {documents}, {downloads}, {home}, {workspace}.",
            schema(json!({"path": {"type": "string"}}), &["path"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::FileRead
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "path") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let dir = match ctx.security.validate_read(&raw) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::failure(e, false),
        };
        if !dir.is_dir() {
            return ToolOutcome::failure(format!("This is not a folder: {}", dir.display()), false);
        }
        match nexus_windows::files::list_dir(&dir, 200) {
            Ok(entries) => {
                if entries.is_empty() {
                    return ToolOutcome::verified(format!("The folder {} is empty.", dir.display()))
                        .with_data(json!({"path": dir.to_string_lossy(), "entries": []}));
                }
                let shown: Vec<String> = entries
                    .iter()
                    .take(18)
                    .map(|e| {
                        if e.is_dir {
                            format!("{}/", e.name)
                        } else {
                            format!("{} ({})", e.name, human_size(e.size))
                        }
                    })
                    .collect();
                let summary = format!(
                    "{} has {} item(s): {}{}",
                    dir.display(),
                    entries.len(),
                    shown.join(", "),
                    if entries.len() > shown.len() { ", …" } else { "" }
                );
                ToolOutcome::verified(summary)
                    .with_data(json!({"path": dir.to_string_lossy(), "entries": entries}))
            }
            Err(e) => ToolOutcome::failure(format!("Could not list the folder: {e}"), true),
        }
    }
}

// ---------------------------------------------------------------------------
// read_file
// ---------------------------------------------------------------------------

pub struct ReadFileTool;

#[async_trait]
impl Tool for ReadFileTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "read_file",
            "Read a text file inside the allowed folders. Returns the text (shortened when long).",
            schema(
                json!({
                    "path": {"type": "string"},
                    "max_chars": {"type": "integer", "minimum": 200, "maximum": 20000}
                }),
                &["path"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::FileRead
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "path") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let max_chars = opt_u64(&args, "max_chars", 4000, 200, 20_000) as usize;
        let path = match ctx.security.validate_read(&raw) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::failure(e, false),
        };
        if path.is_dir() {
            return ToolOutcome::failure(format!("This is a folder, not a file: {}", path.display()), false);
        }
        match nexus_windows::files::read_text(&path, max_chars * 4) {
            Ok((text, bytes_truncated)) => {
                let total = text.chars().count();
                let truncated = bytes_truncated || total > max_chars;
                let shown: String = text.chars().take(max_chars).collect();
                let summary = format!(
                    "Read {} ({} characters{}):\n{}{}",
                    path.display(),
                    total,
                    if truncated { ", shortened" } else { "" },
                    short(&shown, 1800),
                    if truncated { "\n[text shortened; the full text is saved in the task details]" } else { "" }
                );
                ToolOutcome::verified(summary).with_data(json!({
                    "path": path.to_string_lossy(),
                    "text": text,
                    "truncated": truncated
                }))
            }
            Err(e) => ToolOutcome::failure(format!("Could not read the file: {e}"), true),
        }
    }
}

// ---------------------------------------------------------------------------
// write_file
// ---------------------------------------------------------------------------

pub struct WriteFileTool;

#[async_trait]
impl Tool for WriteFileTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "write_file",
            "Create or change a text file inside Desktop, Documents, Downloads or the NEXUS workspace. Executable file types are blocked. The file is read back to verify the write.",
            schema(
                json!({
                    "path": {"type": "string"},
                    "content": {"type": "string"},
                    "mode": {"type": "string", "enum": ["overwrite", "append"], "description": "Default overwrite."}
                }),
                &["path", "content"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::FileWrite
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "path") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if content.len() > 1_000_000 {
            return invalid("The content is too large for one write (1 MB at most).");
        }
        let mode = opt_str(&args, "mode").unwrap_or_else(|| "overwrite".to_string()).to_lowercase();
        let append = match mode.as_str() {
            "overwrite" => false,
            "append" => true,
            other => return invalid(format!("Unknown write mode \"{other}\". Use overwrite or append.")),
        };
        let target = match ctx.security.validate_write(&raw) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::failure(e, false),
        };
        if let Err(e) = nexus_windows::files::write_text(&target, &content, append) {
            return ToolOutcome::failure(format!("Could not write the file: {e}"), true);
        }
        // Verify by reading the file back.
        match std::fs::read_to_string(&target) {
            Ok(written) => {
                let expected_ok = if append {
                    written.ends_with(&content)
                } else {
                    written == content
                };
                if expected_ok {
                    ToolOutcome::verified(format!(
                        "Wrote {} characters ({}) to {}.",
                        content.chars().count(),
                        human_size(content.len() as u64),
                        target.display()
                    ))
                    .with_data(json!({"path": target.to_string_lossy(), "bytes": content.len(), "mode": mode}))
                } else {
                    ToolOutcome::failure(
                        format!("The file {} was written but its content does not match.", target.display()),
                        true,
                    )
                }
            }
            Err(e) => ToolOutcome::failure(
                format!("Wrote the file but could not read it back to verify: {e}"),
                true,
            ),
        }
    }
}

// ---------------------------------------------------------------------------
// create_folder
// ---------------------------------------------------------------------------

pub struct CreateFolderTool;

#[async_trait]
impl Tool for CreateFolderTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "create_folder",
            "Create a folder (including missing parents) inside Desktop, Documents, Downloads or the NEXUS workspace.",
            schema(json!({"path": {"type": "string"}}), &["path"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::FileWrite
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "path") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let target = match ctx.security.validate_write(&raw) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::failure(e, false),
        };
        if target.is_dir() {
            return ToolOutcome::verified(format!("The folder already exists: {}", target.display()))
                .with_data(json!({"path": target.to_string_lossy(), "created": false}));
        }
        match nexus_windows::files::create_dir(&target) {
            Ok(()) if target.is_dir() => ToolOutcome::verified(format!("Created the folder {}.", target.display()))
                .with_data(json!({"path": target.to_string_lossy(), "created": true})),
            Ok(()) => ToolOutcome::failure(format!("The folder {} was not created.", target.display()), true),
            Err(e) => ToolOutcome::failure(format!("Could not create the folder: {e}"), true),
        }
    }
}

// ---------------------------------------------------------------------------
// delete_path
// ---------------------------------------------------------------------------

pub struct DeletePathTool;

#[async_trait]
impl Tool for DeletePathTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "delete_path",
            "Permanently delete a file or folder inside Desktop, Documents, Downloads or the NEXUS workspace. Always asks the user for confirmation first.",
            schema(json!({"path": {"type": "string"}}), &["path"]),
        )
    }
    fn permission(&self) -> Permission {
        Permission::FileDelete
    }
    fn confirm(&self, args: &Value) -> Option<ConfirmRequest> {
        let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        Some(ConfirmRequest {
            title: "Delete this file or folder?".to_string(),
            detail: format!(
                "NEXUS will permanently delete \"{}\". This cannot be undone and needs your confirmation every time.",
                short(raw, 120)
            ),
        })
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let raw = match req_str(&args, "path") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let target = match ctx.security.validate_delete(&raw) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::failure(e, false),
        };
        match nexus_windows::files::delete_path(&target) {
            Ok(()) if !target.exists() => ToolOutcome::verified(format!("Deleted {}.", target.display()))
                .with_data(json!({"path": target.to_string_lossy()})),
            Ok(()) => ToolOutcome::failure(format!("{} still exists after the delete.", target.display()), true),
            Err(e) => ToolOutcome::failure(format!("Could not delete {}: {e}", target.display()), false),
        }
    }
}

// ---------------------------------------------------------------------------
// search_files
// ---------------------------------------------------------------------------

pub struct SearchFilesTool;

#[async_trait]
impl Tool for SearchFilesTool {
    fn spec(&self) -> ToolSpec {
        spec(
            "search_files",
            "Find files by name (part of the name, or a wildcard such as *.txt) inside the allowed folders.",
            schema(
                json!({
                    "path": {"type": "string", "description": "Folder to search in (default {documents})."},
                    "pattern": {"type": "string"},
                    "max_results": {"type": "integer", "minimum": 1, "maximum": 100},
                    "depth": {"type": "integer", "minimum": 1, "maximum": 8}
                }),
                &["pattern"],
            ),
        )
    }
    fn permission(&self) -> Permission {
        Permission::FileRead
    }
    async fn execute(&self, args: Value, ctx: &ToolContext) -> ToolOutcome {
        let pattern = match req_str(&args, "pattern") {
            Ok(v) => v,
            Err(e) => return invalid(e),
        };
        let pattern_for_search = pattern.clone();
        let root_raw = opt_str(&args, "path").unwrap_or_else(|| "{documents}".to_string());
        let root = match ctx.security.validate_read(&root_raw) {
            Ok(p) => p,
            Err(e) => return ToolOutcome::failure(e, false),
        };
        if !root.is_dir() {
            return ToolOutcome::failure(format!("This is not a folder: {}", root.display()), false);
        }
        let max_results = opt_u64(&args, "max_results", 25, 1, 100) as usize;
        let depth = opt_u64(&args, "depth", 4, 1, 8) as usize;
        match tokio::task::spawn_blocking(move || nexus_windows::files::search_files(&root, &pattern_for_search, max_results, depth)).await {
            Ok(Ok(hits)) if hits.is_empty() => {
                ToolOutcome::verified(format!("No files match \"{}\".", short(&pattern, 60))).with_data(json!({"matches": []}))
            }
            Ok(Ok(hits)) => {
                let lines: Vec<String> = hits.iter().take(12).map(|h| format!("- {}", short(h, 120))).collect();
                ToolOutcome::verified(format!("Found {} file(s) matching \"{}\":\n{}", hits.len(), short(&pattern, 60), lines.join("\n")))
                    .with_data(json!({"matches": hits}))
            }
            Ok(Err(e)) => ToolOutcome::failure(format!("Search failed: {e}"), true),
            Err(e) => ToolOutcome::failure(format!("Search task failed: {e}"), true),
        }
    }
}

#[allow(dead_code)]
fn _keep(_args: &Value) -> bool {
    opt_bool(_args, "x", false)
}
