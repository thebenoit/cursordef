//! Background auto-updater powered by `tauri-plugin-updater`.
//! Checks GitHub Releases on startup, downloads and installs any newer version, then restarts.

use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::UpdaterExt;

use crate::app::log::log_warning;

/// Spawns a non-blocking update check shortly after launch; failures are logged and ignored.
pub fn spawn_background_update_check<R: Runtime>(app: &AppHandle<R>) {
    // Skip update checks in debug builds so local dev never overwrites itself.
    if cfg!(debug_assertions) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        check_and_install_update(&handle).await;
    });
}

/// Checks the configured updater endpoint and applies an update when one is available.
async fn check_and_install_update<R: Runtime>(app: &AppHandle<R>) {
    let updater = match app.updater() {
        Ok(updater) => updater,
        Err(error) => return log_warning(&format!("mise à jour indisponible : {error}")),
    };
    let update = match updater.check().await {
        Ok(Some(update)) => update,
        Ok(None) => return,
        Err(error) => return log_warning(&format!("vérification de mise à jour échouée : {error}")),
    };
    if let Err(error) = update.download_and_install(|_, _| {}, || {}).await {
        return log_warning(&format!("installation de la mise à jour échouée : {error}"));
    }
    app.restart();
}
