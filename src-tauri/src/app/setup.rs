//! Startup sequence run from the Tauri `setup` hook.

use tauri::{App, AppHandle, Manager, Runtime};

use crate::app::clock::unix_now_ms;
use crate::app::feature_flags::{FeatureFlagStore, spawn_background_flags_refresh};
use crate::app::log::log_warning;
use crate::app::lookup::on_lookup_shortcut;
use crate::app::onboarding_resume::open_onboarding_at_startup_if_needed;
use crate::app::onboarding_window::show_onboarding_window_or_log;
use crate::app::state::AppState;
use crate::app::tray_actions::tray_actions;
use crate::app::updater::spawn_background_update_check;
use crate::bubble_window::prepare_bubble_window;
use crate::tray::build_tray;
use crate::triggers::hotkey::{DEFAULT_LOOKUP_SHORTCUT, register_lookup_shortcut};
use crate::triggers::shortcut_error::ShortcutError;
use crate::usage_log::{DEFAULT_RETENTION_DAYS, UsageLog};

/// Prepares windows, state, tray and shortcut. Only a missing app data folder is fatal;
/// every other failure is logged and the app keeps running with that feature degraded.
pub fn initialize_app<R: Runtime>(app: &mut App<R>) -> Result<(), Box<dyn std::error::Error>> {
    hide_dock_icon(app);
    let handle = app.handle().clone();
    prepare_bubble_or_log(&handle);
    let app_data_dir = handle.path().app_data_dir()?;
    let usage_log = open_pruned_usage_log(&app_data_dir);
    let feature_flags = FeatureFlagStore::load_from_dir(&app_data_dir);
    let auto_update_enabled = feature_flags.snapshot().auto_update_enabled;
    app.manage(AppState::new(usage_log, feature_flags));
    spawn_background_flags_refresh(&handle);
    build_tray_or_log(&handle);
    register_shortcut_or_warn(&handle);
    open_onboarding_at_startup_if_needed(&handle);
    if auto_update_enabled {
        spawn_background_update_check(&handle);
    }
    Ok(())
}

/// macOS: tray-only app, no Dock icon nor app menu (onboarding windows still show).
#[cfg(target_os = "macos")]
fn hide_dock_icon<R: Runtime>(app: &mut App<R>) {
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

/// Windows: the windows already skip the taskbar where needed.
#[cfg(not(target_os = "macos"))]
fn hide_dock_icon<R: Runtime>(_app: &mut App<R>) {}

/// Turns the bubble into a non-activating panel; lookups fail visibly in the log otherwise.
fn prepare_bubble_or_log<R: Runtime>(app: &AppHandle<R>) {
    if let Err(error) = prepare_bubble_window(app) {
        log_warning(&format!("préparation de la bulle impossible : {error}"));
    }
}

/// Opens the usage log in the app data folder and drops entries past the retention period.
fn open_pruned_usage_log(app_data_dir: &std::path::Path) -> UsageLog {
    let usage_log = UsageLog::new(app_data_dir.to_path_buf());
    if let Err(error) = usage_log.prune_older_than(DEFAULT_RETENTION_DAYS, unix_now_ms()) {
        log_warning(&error.to_string());
    }
    usage_log
}

/// Creates the tray icon; without it the app still answers the shortcut.
fn build_tray_or_log<R: Runtime>(app: &AppHandle<R>) {
    if let Err(error) = build_tray(app, tray_actions()) {
        log_warning(&error.to_string());
    }
}

/// Registers the lookup shortcut; a conflict is reported in French.
fn register_shortcut_or_warn<R: Runtime>(app: &AppHandle<R>) {
    let Err(error) = register_lookup_shortcut(app, DEFAULT_LOOKUP_SHORTCUT, on_lookup_shortcut)
    else {
        return;
    };
    log_warning(&error.to_string());
    // Another app owns the combination: the user must see it, so open the settings window.
    if matches!(error, ShortcutError::AlreadyTaken { .. }) {
        show_onboarding_window_or_log(app);
    }
}
