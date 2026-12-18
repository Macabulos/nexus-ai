//! Shared harness for NEXUS live integration tests.
//!
//! Every harness gets its own throw-away data folder (SQLite database,
//! workspace and screenshots) under the system temp folder, so tests never
//! touch the real NEXUS data or the user's documents.
#![allow(dead_code)]

use nexus_automation::build_registry;
use nexus_browser::BrowserManager;
use nexus_core::{ApprovalHandler, AutoApprove, EngineConfig, EventBus, TaskEngine};
use nexus_database::Database;
use nexus_memory::MemoryStore;
use nexus_security::{PathRoots, Permission, PermissionMode, SecurityManager};
use nexus_vision::VisionService;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub struct Harness {
    pub data_dir: PathBuf,
    pub db: Arc<Database>,
    pub security: Arc<SecurityManager>,
    pub memory: Arc<MemoryStore>,
    pub browser: Arc<BrowserManager>,
    pub vision: Arc<VisionService>,
    pub engine: Arc<TaskEngine>,
    pub events: EventBus,
    pub roots: PathRoots,
}

impl Harness {
    /// Harness whose approvals are all answered with "allow once".
    pub fn new(name: &str) -> Self {
        Self::with_approvals(name, Arc::new(AutoApprove))
    }

    /// Harness with a custom approval handler (for denial / timeout tests).
    pub fn with_approvals(name: &str, approvals: Arc<dyn ApprovalHandler>) -> Self {
        let short = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let data_dir = std::env::temp_dir().join(format!("nexus-test-{name}-{short}"));
        let _ = std::fs::remove_dir_all(&data_dir);
        let screenshots = data_dir.join("screenshots");
        let workspace = data_dir.join("workspace");
        std::fs::create_dir_all(&screenshots).expect("create screenshots dir");
        std::fs::create_dir_all(&workspace).expect("create workspace dir");

        let db = Arc::new(Database::open(data_dir.join("nexus.db")).expect("open test database"));
        let roots = PathRoots::for_current_user(&data_dir);
        let security = Arc::new(SecurityManager::new(db.clone(), roots.clone()));
        let memory = Arc::new(MemoryStore::new(db.clone()));
        let events = EventBus::new();
        let vision = Arc::new(VisionService::new());
        let browser = Arc::new(BrowserManager::new(data_dir.join("browser-profile")));
        let registry = build_registry(vision.clone(), browser.clone());
        let mut config = EngineConfig::default();
        config.screenshot_dir = Some(screenshots);
        config.step_timeout = Duration::from_secs(45);
        config.retry_delay = Duration::from_millis(250);
        let engine = Arc::new(TaskEngine::new(
            registry,
            security.clone(),
            memory.clone(),
            events.clone(),
            approvals,
            config,
        ));
        Self {
            data_dir,
            db,
            security,
            memory,
            browser,
            vision,
            engine,
            events,
            roots,
        }
    }

    /// Permanently allow a permission for this harness (no dialog).
    pub fn allow(&self, permission: Permission) {
        self.security
            .set_mode(permission, PermissionMode::Always)
            .expect("set permission mode");
    }

    pub fn new_conversation(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }

    /// Resolve `{workspace}/name` to the harness workspace folder.
    pub fn workspace_path(&self, token_path: &str) -> PathBuf {
        let rel = token_path.trim_start_matches("{workspace}/").trim_start_matches("{workspace}\\");
        self.roots.workspace.join(rel)
    }

    /// Close the NEXUS browser (if started) and delete the temp data folder.
    pub async fn finish(self) {
        let _ = self.browser.close().await;
        let _ = std::fs::remove_dir_all(&self.data_dir);
    }
}

/// Short unique suffix for names that appear in the offline planner.
pub fn short_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

/// True when a Notepad window is open right now.
pub fn notepad_windows() -> Vec<nexus_computer::WindowInfo> {
    nexus_computer::list_windows()
        .into_iter()
        .filter(|w| {
            let title = w.title.to_lowercase();
            title.contains("notepad") || w.process_name.to_lowercase().contains("notepad")
        })
        .collect()
}
