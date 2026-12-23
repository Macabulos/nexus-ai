//! Concrete NEXUS tools and the function that assembles the tool registry.
//!
//! Each tool declares its permission, optional confirmation and JSON schema,
//! validates its arguments and verifies its result where it can.

pub mod tools;

use nexus_browser::BrowserManager;
use nexus_core::ToolRegistry;
use nexus_vision::VisionService;
use std::sync::Arc;
use tools::browser::{
    BrowserClickTool, BrowserCloseTool, BrowserDownloadTool, BrowserLinksTool, BrowserOpenTool, BrowserPressTool,
    BrowserReadTool, BrowserScreenshotTool, BrowserSearchTool, BrowserTypeTool, BrowserWaitTool,
};
use tools::files::{CreateFolderTool, DeletePathTool, ListFilesTool, ReadFileTool, SearchFilesTool, WriteFileTool};
use tools::input::{ClickTool, PressKeysTool, ScrollTool, TypeTextTool};
use tools::screen::{
    ClickElementTool, DrawTool, FindElementsTool, ReadScreenTool, ScreenshotTool, SetElementTextTool, WaitForScreenChangeTool,
};
use tools::system::{
    ClipboardTool, FocusWindowTool, LaunchAppTool, ListProcessesTool, ListWindowsTool, NotifyTool, OpenFolderTool,
    OpenUrlTool, RecallTool, RememberTool, SystemInfoTool, WaitTool, WindowActionTool,
};
use tools::Deps;

/// Build the full NEXUS tool registry.
pub fn build_registry(vision: Arc<VisionService>, browser: Arc<BrowserManager>) -> Arc<ToolRegistry> {
    let deps = Deps::new(vision, browser);
    let registry = ToolRegistry::new();

    // System and windows.
    registry.register(Arc::new(LaunchAppTool));
    registry.register(Arc::new(ListWindowsTool));
    registry.register(Arc::new(FocusWindowTool));
    registry.register(Arc::new(WindowActionTool));
    registry.register(Arc::new(ListProcessesTool));
    registry.register(Arc::new(SystemInfoTool));
    registry.register(Arc::new(ClipboardTool));
    registry.register(Arc::new(OpenFolderTool));
    registry.register(Arc::new(OpenUrlTool));
    registry.register(Arc::new(NotifyTool));
    registry.register(Arc::new(WaitTool));
    registry.register(Arc::new(RememberTool));
    registry.register(Arc::new(RecallTool));

    // Screen and vision.
    registry.register(Arc::new(ScreenshotTool));
    registry.register(Arc::new(ReadScreenTool {
        vision: deps.vision.clone(),
    }));
    registry.register(Arc::new(FindElementsTool {
        vision: deps.vision.clone(),
    }));
    registry.register(Arc::new(ClickElementTool {
        vision: deps.vision.clone(),
    }));
    registry.register(Arc::new(DrawTool {
        vision: deps.vision.clone(),
    }));
    registry.register(Arc::new(SetElementTextTool {
        vision: deps.vision.clone(),
    }));
    registry.register(Arc::new(WaitForScreenChangeTool {
        vision: deps.vision.clone(),
    }));

    // Mouse and keyboard.
    registry.register(Arc::new(ClickTool));
    registry.register(Arc::new(TypeTextTool {
        vision: deps.vision.clone(),
    }));
    registry.register(Arc::new(PressKeysTool));
    registry.register(Arc::new(ScrollTool));

    // Browser.
    registry.register(Arc::new(BrowserOpenTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserSearchTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserReadTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserLinksTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserClickTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserTypeTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserPressTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserWaitTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserScreenshotTool { deps: deps.clone() }));
    registry.register(Arc::new(BrowserDownloadTool));
    registry.register(Arc::new(BrowserCloseTool { deps }));

    // Files.
    registry.register(Arc::new(ListFilesTool));
    registry.register(Arc::new(ReadFileTool));
    registry.register(Arc::new(WriteFileTool));
    registry.register(Arc::new(CreateFolderTool));
    registry.register(Arc::new(DeletePathTool));
    registry.register(Arc::new(SearchFilesTool));

    Arc::new(registry)
}

pub use tools::system::resolve_allowlist_key;
