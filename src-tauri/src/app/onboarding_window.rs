//! The onboarding window (API key, permissions): shown on demand, hidden instead of destroyed.

use tauri::{AppHandle, Manager, Runtime, Window, WindowEvent};

use crate::app::log::log_warning;

/// Label of the onboarding window declared in tauri.conf.json.
pub const ONBOARDING_WINDOW_LABEL: &str = "onboarding";

/// Shows, restores and focuses the onboarding window.
pub fn show_onboarding_window<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let window = app
        .get_webview_window(ONBOARDING_WINDOW_LABEL)
        .ok_or_else(|| "La fenêtre de configuration est introuvable.".to_string())?;
    // A minimized window would stay invisible after `show`.
    window.unminimize().map_err(onboarding_window_error)?;
    window.show().map_err(onboarding_window_error)?;
    window.set_focus().map_err(onboarding_window_error)
}

/// Same as `show_onboarding_window`, for callers that can only log (tray, second launch).
pub fn show_onboarding_window_or_log<R: Runtime>(app: &AppHandle<R>) {
    if let Err(error) = show_onboarding_window(app) {
        log_warning(&error);
    }
}

/// Window event hook: closing onboarding hides it, so "Configurer…" can show it again.
pub fn hide_onboarding_instead_of_closing<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != ONBOARDING_WINDOW_LABEL {
        return;
    }
    api.prevent_close();
    if let Err(error) = window.hide() {
        log_warning(&format!(
            "impossible de masquer la fenêtre de configuration ({error})"
        ));
    }
}

/// French error for a failed window operation.
fn onboarding_window_error(error: tauri::Error) -> String {
    format!("Impossible d'afficher la fenêtre de configuration ({error}).")
}
