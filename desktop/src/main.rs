//! NEXUS AI desktop application: wires the task engine, tools, vision,
//! browser, voice, security and memory to the Tauri web view.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod approvals;
mod commands;
#[cfg(windows)]
mod hotkey;
mod qwen;
mod state;

use state::AppState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Manager, RunEvent, State};

static CLEANED_UP: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
fn fatal_box(text: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let message: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "NEXUS AI".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = MessageBoxW(None, PCWSTR(message.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

fn main() {
    // Physical-pixel coordinates for automation on scaled displays.
    nexus_computer::init();

    let state = match AppState::initialize() {
        Ok(state) => state,
        Err(message) => {
            eprintln!("NEXUS could not start: {message}");
            #[cfg(windows)]
            fatal_box(&format!("NEXUS could not start.\n\n{message}"));
            std::process::exit(1);
        }
    };

    let app = tauri::Builder::default()
        .manage(state.clone())
        .invoke_handler(tauri::generate_handler![
            commands::app_bootstrap,
            commands::send_message,
            commands::cancel_task,
            commands::emergency_stop,
            commands::clear_emergency_stop,
            commands::respond_approval,
            commands::list_conversations,
            commands::get_messages,
            commands::create_conversation,
            commands::rename_conversation,
            commands::delete_conversation,
            commands::list_tasks,
            commands::get_task_detail,
            commands::list_audit,
            commands::get_permissions,
            commands::set_permission,
            commands::add_app_allowlist,
            commands::remove_app_allowlist,
            commands::set_domain_policy,
            commands::add_domain,
            commands::remove_domain,
            commands::get_provider_config,
            commands::save_provider_config,
            commands::test_provider,
            commands::get_app_settings,
            commands::save_app_settings,
            commands::voice_status,
            commands::voice_setup_status,
            commands::install_voice,
            commands::start_listening,
            commands::stop_listening,
            commands::test_voice,
            commands::stop_speaking,
            commands::list_preferences,
            commands::save_preference,
            commands::delete_preference,
            commands::export_memory,
            commands::wipe_memory,
            commands::wipe_all,
            commands::memory_stats,
            commands::browser_status,
            commands::close_browser,
            commands::window_minimize,
            commands::window_toggle_maximize,
            commands::window_close,
            commands::window_bar,
            commands::open_data_folder,
            commands::get_policy,
        ])
        .build(tauri::generate_context!())
        .expect("NEXUS could not create the main window");

    let handle = app.handle().clone();
    state.spawn_event_forwarder(handle.clone());
    // Linux has no global hotkeys yet; the buttons still work.
    #[cfg(windows)]
    hotkey::spawn_hotkeys(state.clone(), handle.clone());

    app.run(move |app_handle, event| match event {
        // Close the NEXUS browser that NEXUS started before the process exits.
        RunEvent::ExitRequested { api, code, .. } => {
            if code.is_none() && !CLEANED_UP.swap(true, Ordering::SeqCst) {
                api.prevent_exit();
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let state: State<'_, Arc<AppState>> = handle.state();
                    state.shutdown();
                    let _ = state.browser.close().await;
                    drop(state);
                    handle.exit(0);
                });
            }
        }
        RunEvent::Exit => {
            let state: State<'_, Arc<AppState>> = app_handle.state();
            state.shutdown();
        }
        _ => {}
    });
}
