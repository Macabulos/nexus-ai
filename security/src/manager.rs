use crate::paths::{validate_delete, validate_read, validate_write, PathRoots};
use crate::permissions::{Gate, Permission, PermissionMode};
use crate::validate::{normalize_app_key, sanitize_url, validate_process_launch};
use nexus_database::{AppAllowlistRecord, AuditRecord, Database, NewAudit};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Built-in app allowlist. Keys match the resolver in `nexus-windows`.
pub const DEFAULT_APPS: &[(&str, &str)] = &[
    ("chrome", "Google Chrome"),
    ("msedge", "Microsoft Edge"),
    ("firefox", "Mozilla Firefox"),
    ("brave", "Brave"),
    ("notepad", "Notepad"),
    ("calculator", "Calculator"),
    ("mspaint", "Paint"),
    ("explorer", "File Explorer"),
    ("settings", "Settings"),
    ("vscode", "Visual Studio Code"),
    ("winword", "Microsoft Word"),
    ("excel", "Microsoft Excel"),
    ("powerpnt", "Microsoft PowerPoint"),
    ("outlook", "Microsoft Outlook"),
    ("snippingtool", "Snipping Tool"),
];

const KEY_DOMAIN_RESTRICTED: &str = "browser.allowlist_only";
const KEY_ALLOWLIST_SEEDED: &str = "security.allowlist_seeded";

/// Central policy and audit point for all agent actions.
pub struct SecurityManager {
    db: Arc<Database>,
    roots: PathRoots,
    emergency: AtomicBool,
    emergency_reason: Mutex<Option<String>>,
    domain_restricted: AtomicBool,
}

impl SecurityManager {
    pub fn new(db: Arc<Database>, roots: PathRoots) -> Self {
        let restricted = db
            .get_setting(KEY_DOMAIN_RESTRICTED)
            .ok()
            .flatten()
            .as_deref()
            == Some("1");
        if db.get_setting(KEY_ALLOWLIST_SEEDED).ok().flatten().is_none() {
            for (key, display) in DEFAULT_APPS {
                let _ = db.add_app_allowlist(key, display, None);
            }
            let _ = db.set_setting(KEY_ALLOWLIST_SEEDED, "1");
        }
        Self {
            db,
            roots,
            emergency: AtomicBool::new(false),
            emergency_reason: Mutex::new(None),
            domain_restricted: AtomicBool::new(restricted),
        }
    }

    pub fn roots(&self) -> &PathRoots {
        &self.roots
    }

    pub fn db(&self) -> &Arc<Database> {
        &self.db
    }

    // -- permissions -------------------------------------------------------

    /// Current mode for a permission. A missing row means "ask".
    pub fn permission_mode(&self, permission: Permission) -> PermissionMode {
        self.db
            .list_permissions()
            .ok()
            .and_then(|list| list.into_iter().find(|p| p.id == permission.key()))
            .map(|p| PermissionMode::parse(&p.mode))
            .unwrap_or(PermissionMode::Ask)
    }

    /// Decide whether an action may run now, needs approval, or is blocked.
    pub fn check(&self, permission: Permission) -> Gate {
        if self.is_emergency_stopped() {
            return Gate::Blocked("Emergency stop is active. Clear it before NEXUS can act again.".to_string());
        }
        match self.permission_mode(permission) {
            PermissionMode::Always => Gate::Allowed,
            PermissionMode::Denied => Gate::Blocked(format!(
                "\"{}\" is denied in Security settings.",
                permission.title()
            )),
            PermissionMode::Ask => Gate::NeedsApproval,
        }
    }

    pub fn set_mode(&self, permission: Permission, mode: PermissionMode) -> Result<(), String> {
        self.db
            .set_permission(permission.key(), mode == PermissionMode::Always, mode.as_str())
            .map_err(|e| e.to_string())?;
        let target = permission.key();
        let outcome = mode.as_str();
        self.audit(
            "user",
            "permission.set",
            Some(target),
            outcome,
            Some("Changed in Security settings or approval dialog."),
        );
        Ok(())
    }

    /// Remember "Always allow" for a permission.
    pub fn grant_always(&self, permission: Permission) {
        let _ = self.set_mode(permission, PermissionMode::Always);
    }

    // -- emergency stop ----------------------------------------------------

    pub fn emergency_stop(&self, reason: &str) {
        self.emergency.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.emergency_reason.lock() {
            *guard = Some(reason.to_string());
        }
        self.audit("user", "emergency_stop.triggered", None, "stopped", Some(reason));
    }

    pub fn clear_emergency_stop(&self) {
        self.emergency.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.emergency_reason.lock() {
            *guard = None;
        }
        self.audit("user", "emergency_stop.cleared", None, "ok", None);
    }

    pub fn is_emergency_stopped(&self) -> bool {
        self.emergency.load(Ordering::SeqCst)
    }

    pub fn emergency_reason(&self) -> Option<String> {
        self.emergency_reason.lock().ok().and_then(|g| g.clone())
    }

    // -- audit log ---------------------------------------------------------

    pub fn audit(&self, actor: &str, action: &str, target: Option<&str>, outcome: &str, detail: Option<&str>) {
        let _ = self.db.add_audit(&NewAudit {
            actor,
            action,
            target,
            outcome,
            detail,
        });
    }

    pub fn recent_audit(&self, limit: usize) -> Vec<AuditRecord> {
        self.db.list_audit(limit).unwrap_or_default()
    }

    // -- app allowlist -----------------------------------------------------

    pub fn app_allowlist(&self) -> Vec<AppAllowlistRecord> {
        self.db.list_app_allowlist().unwrap_or_default()
    }

    pub fn is_app_allowed(&self, key: &str) -> bool {
        let key = key.trim().to_lowercase();
        self.db
            .list_app_allowlist()
            .map(|list| list.iter().any(|a| a.app_key == key))
            .unwrap_or(false)
    }

    /// Add (or update) an app allowlist entry. Returns the normalized key.
    pub fn add_app(&self, key: &str, display_name: &str, exe_path: Option<&str>) -> Result<String, String> {
        let key = normalize_app_key(key)?;
        let display = display_name.trim();
        if display.is_empty() {
            return Err("The display name is empty.".to_string());
        }
        self.db
            .add_app_allowlist(&key, display, exe_path)
            .map_err(|e| e.to_string())?;
        self.audit("user", "allowlist.app.added", Some(&key), "ok", Some(display));
        Ok(key)
    }

    pub fn remove_app(&self, key: &str) -> bool {
        let removed = self.db.remove_app_allowlist(key).unwrap_or(false);
        if removed {
            self.audit("user", "allowlist.app.removed", Some(key), "ok", None);
        }
        removed
    }

    // -- browser policy ----------------------------------------------------

    pub fn domain_restricted(&self) -> bool {
        self.domain_restricted.load(Ordering::SeqCst)
    }

    /// When on, the browser may open only domains on the allowlist.
    pub fn set_domain_restricted(&self, on: bool) {
        self.domain_restricted.store(on, Ordering::SeqCst);
        let _ = self.db.set_setting(KEY_DOMAIN_RESTRICTED, if on { "1" } else { "0" });
        self.audit(
            "user",
            "browser.allowlist_only",
            None,
            "ok",
            Some(if on { "enabled" } else { "disabled" }),
        );
    }

    pub fn domains(&self) -> Vec<String> {
        self.db.list_domain_allowlist().unwrap_or_default()
    }

    pub fn add_domain(&self, raw: &str) -> Result<String, String> {
        let host = raw
            .trim()
            .trim_matches('/')
            .to_lowercase();
        let host = host
            .strip_prefix("https://")
            .or_else(|| host.strip_prefix("http://"))
            .unwrap_or(&host);
        let host = host.split('/').next().unwrap_or("").split(':').next().unwrap_or("");
        if host.is_empty()
            || host.len() > 253
            || !host.contains('.')
            || !host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        {
            return Err(format!("\"{raw}\" is not a valid domain (example: github.com)."));
        }
        self.db.add_domain_allowlist(host).map_err(|e| e.to_string())?;
        self.audit("user", "allowlist.domain.added", Some(host), "ok", None);
        Ok(host.to_string())
    }

    pub fn remove_domain(&self, domain: &str) -> bool {
        let removed = self.db.remove_domain_allowlist(domain).unwrap_or(false);
        if removed {
            self.audit("user", "allowlist.domain.removed", Some(domain), "ok", None);
        }
        removed
    }

    /// Validate and normalize a URL for browser navigation.
    pub fn check_url(&self, raw: &str) -> Result<String, String> {
        let url = sanitize_url(raw)?;
        let host = url.host_str().unwrap_or("").to_lowercase();
        if self.domain_restricted() {
            let allowed = self.domains().iter().any(|d| {
                let d = d.to_lowercase();
                host == d || host.ends_with(&format!(".{d}"))
            });
            if !allowed {
                return Err(format!(
                    "{host} is not on the browser domain allowlist. Add it in Security settings first."
                ));
            }
        }
        Ok(url.to_string())
    }

    // -- paths -------------------------------------------------------------

    pub fn expand_path(&self, raw: &str) -> PathBuf {
        crate::paths::expand_tokens(raw, &self.roots)
    }

    pub fn validate_read(&self, raw: &str) -> Result<PathBuf, String> {
        validate_read(raw, &self.roots)
    }

    pub fn validate_write(&self, raw: &str) -> Result<PathBuf, String> {
        validate_write(raw, &self.roots)
    }

    pub fn validate_delete(&self, raw: &str) -> Result<PathBuf, String> {
        validate_delete(raw, &self.roots)
    }

    pub fn validate_launch(&self, exe: &Path, args: &[String]) -> Result<(), String> {
        validate_process_launch(exe, args)
    }
}
