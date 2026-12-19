//! cursordef — highlight a term anywhere, get its in-context definition in a bubble.
//! This file only assembles the Tauri builder; the wiring lives in `app`.

pub mod ai;
pub mod app;
pub mod bubble_window;
pub mod capture;
pub mod domain;
pub mod privacy;
pub mod secrets;
pub mod tray;
pub mod triggers;
pub mod usage_log;

use app::commands;
use app::onboarding_resume::OnboardingResumeState;
use app::onboarding_window::{hide_onboarding_instead_of_closing, show_onboarding_window_or_log};
use app::setup::initialize_app;

/// Starts the tray app; windows are created hidden and shown on demand.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Single-instance must be the first plugin: a second launch refocuses onboarding and exits.
    let builder = tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        show_onboarding_window_or_log(app);
    }));
    with_platform_plugins(builder)
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Managed before `setup`: the onboarding page may ask for its start step right away.
        .manage(OnboardingResumeState::default())
        .invoke_handler(tauri::generate_handler![
            commands::save_api_key,
            commands::delete_api_key,
            commands::get_api_key_status,
            commands::has_api_key,
            commands::get_permission_status,
            commands::request_accessibility_permission,
            commands::request_screen_recording_permission,
            commands::get_onboarding_start_step,
            commands::forget_screen_recording_request,
            commands::open_privacy_settings,
            commands::get_shortcut_label,
            commands::get_feature_flags,
            commands::rate_definition,
            commands::retry_lookup,
            commands::explain_simpler,
            commands::copy_text,
            commands::open_onboarding,
            commands::close_bubble,
        ])
        .on_window_event(hide_onboarding_instead_of_closing)
        .setup(|app| initialize_app(app))
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// macOS: the non-activating bubble panel needs `tauri-nspanel`.
#[cfg(target_os = "macos")]
fn with_platform_plugins(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder.plugin(tauri_nspanel::init())
}

/// Other platforms: no extra plugin.
#[cfg(not(target_os = "macos"))]
fn with_platform_plugins(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
}
