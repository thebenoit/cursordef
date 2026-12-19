//! Behavior behind the tray menu items (the tray module only owns the menu UI).

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

use crate::app::clock::unix_now_ms;
use crate::app::lookup::close_active_lookup;
use crate::app::onboarding_window::show_onboarding_window_or_log;
use crate::app::state::AppState;
use crate::tray::TrayActions;
use crate::usage_log::UsageLogError;

/// Callbacks wired into `build_tray`.
pub fn tray_actions<R: Runtime>() -> TrayActions<R> {
    TrayActions {
        on_pause_changed: Box::new(apply_pause_state),
        on_configure: Box::new(show_onboarding_window_or_log),
        on_export_log: Box::new(export_usage_log),
        on_clear_log: Box::new(clear_usage_log),
        on_quit: Box::new(quit_app),
    }
}

/// Stores the pause flag; pausing also closes the bubble on screen.
fn apply_pause_state<R: Runtime>(app: &AppHandle<R>, paused: bool) {
    app.state::<AppState>().set_paused(paused);
    if paused {
        close_active_lookup(app, None);
    }
}

/// Exports the log into `downloads_dir` (the tray resolves the Downloads folder).
fn export_usage_log<R: Runtime>(
    app: &AppHandle<R>,
    downloads_dir: &Path,
) -> Result<PathBuf, UsageLogError> {
    app.state::<AppState>()
        .usage_log
        .export_to_file(downloads_dir, unix_now_ms())
}

/// Erases the log (the tray already asked for confirmation).
fn clear_usage_log<R: Runtime>(app: &AppHandle<R>) -> Result<(), UsageLogError> {
    app.state::<AppState>().usage_log.clear()
}

/// Logs the lookup on screen, then exits.
fn quit_app<R: Runtime>(app: &AppHandle<R>) {
    close_active_lookup(app, None);
    app.exit(0);
}
