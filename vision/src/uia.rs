//! UI Automation: read the control tree of apps and windows, find controls by
//! name or role, set text of edit fields, and read the focused field's value.
//!
//! The agent prefers these accessibility APIs over raw pixels: they are
//! reliable when windows move or resize.

use crate::error::{VResult, VisionError};
use crate::{ElementQuery, UiElement};
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::BSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationValuePattern, UIA_ValuePatternId,
};

const MAX_NODES: usize = 700;
const MAX_DEPTH: usize = 9;
const TIME_BUDGET: Duration = Duration::from_millis(2500);

fn automation() -> VResult<IUIAutomation> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| VisionError::UiAutomation(format!("Could not start UI Automation: {e}")))
    }
}

fn role_name(control_type: i32) -> &'static str {
    match control_type {
        50000 => "button",
        50001 => "calendar",
        50002 => "checkbox",
        50003 => "combobox",
        50004 => "edit",
        50005 => "hyperlink",
        50006 => "image",
        50007 => "listitem",
        50008 => "list",
        50009 => "menu",
        50010 => "menubar",
        50011 => "menuitem",
        50012 => "progressbar",
        50013 => "radiobutton",
        50014 => "scrollbar",
        50015 => "slider",
        50016 => "spinner",
        50017 => "statusbar",
        50018 => "tab",
        50019 => "tabitem",
        50020 => "text",
        50021 => "toolbar",
        50022 => "tooltip",
        50023 => "tree",
        50024 => "treeitem",
        50025 => "custom",
        50026 => "group",
        50027 => "thumb",
        50028 => "datagrid",
        50029 => "dataitem",
        50030 => "document",
        50031 => "splitbutton",
        50032 => "window",
        50033 => "pane",
        50034 => "header",
        50035 => "headeritem",
        50036 => "table",
        50037 => "separator",
        50039 => "appbar",
        _ => "other",
    }
}

fn is_interactive(role: &str) -> bool {
    matches!(
        role,
        "button"
            | "edit"
            | "hyperlink"
            | "checkbox"
            | "combobox"
            | "menuitem"
            | "tabitem"
            | "listitem"
            | "radiobutton"
            | "splitbutton"
            | "treeitem"
            | "slider"
            | "spinner"
            | "dataitem"
    )
}

/// Read the useful properties of one element. Returns None for containers and
/// invisible elements.
fn read_element(el: &IUIAutomationElement) -> Option<UiElement> {
    unsafe {
        let control_type = el.CurrentControlType().map(|t| t.0).unwrap_or(0);
        let role = role_name(control_type);
        // Containers carry no action and would only add noise.
        if matches!(
            role,
            "window" | "pane" | "group" | "toolbar" | "scrollbar" | "separator" | "thumb" | "image" | "header" | "headeritem"
                | "menubar" | "statusbar" | "list" | "tree" | "menu" | "tab" | "table" | "datagrid" | "calendar" | "other"
        ) {
            return None;
        }
        let offscreen = el.CurrentIsOffscreen().map(|b| b.as_bool()).unwrap_or(true);
        if offscreen {
            return None;
        }
        let rect = el.CurrentBoundingRectangle().ok()?;
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            return None;
        }
        let name = el.CurrentName().map(|b| b.to_string()).unwrap_or_default().trim().to_string();
        let automation_id = el
            .CurrentAutomationId()
            .map(|b| b.to_string())
            .unwrap_or_default()
            .trim()
            .to_string();
        if name.is_empty() && !is_interactive(role) {
            return None;
        }
        let class_name = el.CurrentClassName().map(|b| b.to_string()).unwrap_or_default().trim().to_string();
        let enabled = el.CurrentIsEnabled().map(|b| b.as_bool()).unwrap_or(true);
        let process_id = el.CurrentProcessId().map(|p| p as u32).unwrap_or(0);
        let center_x = rect.left + width / 2;
        let center_y = rect.top + height / 2;
        Some(UiElement {
            role: role.to_string(),
            name,
            automation_id,
            class_name,
            x: rect.left,
            y: rect.top,
            width,
            height,
            center_x,
            center_y,
            enabled,
            process_id,
        })
    }
}

fn resolve_root(auto: &IUIAutomation, window_title: Option<&str>) -> VResult<IUIAutomationElement> {
    let title = window_title.map(|t| t.trim()).filter(|t| !t.is_empty());
    if let Some(title) = title {
        let win = nexus_computer::find_window(title)
            .ok_or_else(|| VisionError::NotFound(format!("No open window matches \"{title}\".")))?;
        unsafe { auto.ElementFromHandle(HWND(win.hwnd as *mut c_void)) }
            .map_err(|e| VisionError::UiAutomation(format!("Could not read window \"{title}\": {e}")))
    } else {
        unsafe { auto.GetRootElement() }.map_err(|e| VisionError::UiAutomation(format!("Could not read the desktop: {e}")))
    }
}

fn matches_query(el: &UiElement, q: &ElementQuery) -> bool {
    if let Some(role) = q.role.as_ref().map(|r| r.trim().to_lowercase()).filter(|r| !r.is_empty()) {
        if el.role != role {
            return false;
        }
    }
    match q.name.as_ref().map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()) {
        None => q.include_text || q.all || is_interactive(&el.role) || el.role == "custom",
        Some(needle) => {
            el.name.to_lowercase().contains(&needle) || el.automation_id.to_lowercase().contains(&needle)
        }
    }
}

fn rank(el: &UiElement, needle: &str) -> i32 {
    let name = el.name.to_lowercase();
    let base = if name == needle {
        0
    } else if name.starts_with(needle) {
        1000
    } else if name.contains(needle) {
        2000
    } else if el.automation_id.to_lowercase().contains(needle) {
        3000
    } else {
        4000
    };
    base - if is_interactive(&el.role) { 100 } else { 0 }
}

/// Walk the control view tree under `root` and collect matching elements with
/// their COM references (used for actions).
fn collect(
    auto: &IUIAutomation,
    root: &IUIAutomationElement,
    query: &ElementQuery,
) -> VResult<Vec<(UiElement, IUIAutomationElement)>> {
    let walker = unsafe { auto.ControlViewWalker() }
        .map_err(|e| VisionError::UiAutomation(format!("Could not open the control view: {e}")))?;
    let started = Instant::now();
    let mut found: Vec<(UiElement, IUIAutomationElement)> = Vec::new();
    let mut stack: Vec<(IUIAutomationElement, usize)> = vec![(root.clone(), 0)];
    let mut visited = 0usize;
    while let Some((parent, depth)) = stack.pop() {
        if visited >= MAX_NODES || started.elapsed() > TIME_BUDGET {
            break;
        }
        let mut siblings: Vec<IUIAutomationElement> = Vec::new();
        let mut child = unsafe { walker.GetFirstChildElement(&parent) };
        while let Ok(el) = child {
            visited += 1;
            if visited >= MAX_NODES {
                break;
            }
            // NEXUS shows the user's own words, so "click Save" would match its own window.
            if unsafe { el.CurrentProcessId() }.is_ok_and(|pid| pid as u32 == std::process::id()) {
                child = unsafe { walker.GetNextSiblingElement(&el) };
                continue;
            }
            if let Some(info) = read_element(&el) {
                if matches_query(&info, query) {
                    found.push((info, el.clone()));
                }
            }
            siblings.push(el.clone());
            child = unsafe { walker.GetNextSiblingElement(&el) };
        }
        if depth < MAX_DEPTH {
            for el in siblings.into_iter().rev() {
                stack.push((el, depth + 1));
            }
        }
    }
    Ok(found)
}

/// Find UI elements. With a name, results are ranked (exact, prefix, contains).
pub async fn find_elements(query: ElementQuery) -> VResult<Vec<UiElement>> {
    tokio::task::spawn_blocking(move || find_blocking(query))
        .await
        .map_err(|e| VisionError::UiAutomation(format!("UI Automation task failed: {e}")))?
}

fn find_blocking(query: ElementQuery) -> VResult<Vec<UiElement>> {
    let auto = automation()?;
    let root = resolve_root(&auto, query.window_title.as_deref())?;
    let mut items = collect(&auto, &root, &query)?;
    if let Some(needle) = query.name.as_ref().map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()) {
        items.sort_by_key(|(el, _)| rank(el, &needle));
    }
    let limit = if query.limit == 0 { 30 } else { query.limit.min(200) };
    items.truncate(limit);
    Ok(items.into_iter().map(|(el, _)| el).collect())
}

/// Set the text of the best matching edit field through its ValuePattern, then
/// read the value back to verify it.
pub async fn set_element_value(query: ElementQuery, text: String) -> VResult<UiElement> {
    tokio::task::spawn_blocking(move || set_value_blocking(query, text))
        .await
        .map_err(|e| VisionError::UiAutomation(format!("UI Automation task failed: {e}")))?
}

fn set_value_blocking(mut query: ElementQuery, text: String) -> VResult<UiElement> {
    query.include_text = false;
    let auto = automation()?;
    let root = resolve_root(&auto, query.window_title.as_deref())?;
    let mut items = collect(&auto, &root, &query)?;
    let needle = query.name.as_ref().map(|n| n.trim().to_lowercase()).unwrap_or_default();
    let edit_first = |el: &UiElement| -> i32 {
        if el.role == "edit" || el.role == "document" { 0 } else { 100 }
    };
    items.sort_by_key(|(el, _)| {
        let r = if needle.is_empty() { 0 } else { rank(el, &needle) };
        (r, edit_first(el))
    });
    if items.is_empty() {
        return Err(VisionError::NotFound(if needle.is_empty() {
            "No editable field was found.".to_string()
        } else {
            format!("No editable field matches \"{needle}\".")
        }));
    }
    let mut last_error = String::new();
    for (info, el) in items {
        let pattern: Result<IUIAutomationValuePattern, _> =
            unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) };
        let Ok(pattern) = pattern else {
            last_error = "the element does not support text input".to_string();
            continue;
        };
        let target = BSTR::from(text.as_str());
        if let Err(e) = unsafe { pattern.SetValue(&target) } {
            last_error = format!("SetValue failed: {e}");
            continue;
        }
        // Verify by reading the value back.
        let current = unsafe { pattern.CurrentValue() }.map(|b| b.to_string()).unwrap_or_default();
        if current == text {
            return Ok(info);
        }
        return Err(VisionError::Failed(format!(
            "The field now reads \"{}\" instead of the requested text. Some apps format input as you type.",
            current.chars().take(80).collect::<String>()
        )));
    }
    Err(VisionError::Failed(format!(
        "Could not set the text ({last_error}). Click the field and use type_text instead."
    )))
}

/// Read the value of the focused edit field (used to verify typing).
pub async fn focused_value() -> Option<String> {
    tokio::task::spawn_blocking(|| -> Option<String> {
        let auto = automation().ok()?;
        let el = unsafe { auto.GetFocusedElement() }.ok()?;
        let pattern: IUIAutomationValuePattern = unsafe { el.GetCurrentPatternAs(UIA_ValuePatternId) }.ok()?;
        let value = unsafe { pattern.CurrentValue() }.ok()?.to_string();
        Some(value)
    })
    .await
    .ok()
    .flatten()
}

/// Short description of the focused element (role and name).
pub async fn focused_element() -> Option<UiElement> {
    tokio::task::spawn_blocking(|| -> Option<UiElement> {
        let auto = automation().ok()?;
        let el = unsafe { auto.GetFocusedElement() }.ok()?;
        read_element(&el)
    })
    .await
    .ok()
    .flatten()
}
