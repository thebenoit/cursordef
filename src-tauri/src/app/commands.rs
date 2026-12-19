//! Tauri commands called by the bubble (`src/popup/commands.ts`) and onboarding
//! (`src/onboarding/api.ts`). Names are fixed by the frontends; errors are French strings.

use tauri::{AppHandle, Manager, Runtime};

use crate::app::clipboard::copy_text_to_clipboard;
use crate::app::lookup;
use crate::app::onboarding_window::show_onboarding_window;
use crate::app::permissions::{self, PermissionStatus};
use crate::app::privacy_settings::{self, parse_privacy_settings_kind};
use crate::app::state::AppState;
use crate::domain::Rating;
use crate::secrets;
use crate::triggers::hotkey::default_shortcut_label;

// --- Onboarding ---

/// Stores the API key in the OS keychain (blocking call kept off the main thread).
#[tauri::command]
pub async fn save_api_key(key: String) -> Result<(), String> {
    let saved = tauri::async_runtime::spawn_blocking(move || secrets::save_api_key(&key)).await;
    match saved {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(error) => Err(format!("Enregistrement de la clé interrompu ({error}).")),
    }
}

/// True when a key is stored on this machine.
#[tauri::command]
pub async fn has_api_key() -> bool {
    tauri::async_runtime::spawn_blocking(secrets::has_api_key)
        .await
        .unwrap_or(false)
}

/// Accessibility / Screen Recording state, without prompting.
#[tauri::command]
pub fn get_permission_status() -> PermissionStatus {
    permissions::current_permission_status()
}

/// Shows the macOS Accessibility prompt; returns whether it is granted now.
#[tauri::command]
pub fn request_accessibility_permission() -> bool {
    permissions::request_accessibility_permission()
}

/// Shows the macOS Screen Recording prompt; returns whether it is granted now.
#[tauri::command]
pub fn request_screen_recording_permission() -> bool {
    permissions::request_screen_recording_permission()
}

/// Opens the privacy pane for `kind` ("accessibility" or "screen_recording").
#[tauri::command]
pub async fn open_privacy_settings(kind: String) -> Result<(), String> {
    let kind = parse_privacy_settings_kind(&kind)?;
    let opened =
        tauri::async_runtime::spawn_blocking(move || privacy_settings::open_privacy_settings(kind))
            .await;
    opened.unwrap_or_else(|error| Err(format!("Ouverture des réglages interrompue ({error}).")))
}

/// Display label of the lookup shortcut, e.g. "⌃⌥D".
#[tauri::command]
pub fn get_shortcut_label() -> String {
    default_shortcut_label()
}

// --- Bubble ---

/// Stores 👍/👎/none for the lookup on screen.
#[tauri::command]
pub fn rate_definition<R: Runtime>(
    app: AppHandle<R>,
    lookup_id: u64,
    rating: Rating,
) -> Result<(), String> {
    app.state::<AppState>()
        .lookups
        .set_rating(lookup_id, rating)
        .map_err(|error| error.to_string())
}

/// "Réessayer" / "Régénérer": streams the same request again (same lookup id).
#[tauri::command]
pub fn retry_lookup<R: Runtime>(app: AppHandle<R>, lookup_id: u64) -> Result<(), String> {
    lookup::retry_lookup(&app, lookup_id)
}

/// Copies the definition text to the system clipboard.
#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    copy_text_to_clipboard(&text)
}

/// Shows the onboarding window (API key, permissions).
#[tauri::command]
pub fn open_onboarding<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    show_onboarding_window(&app)
}

/// Hides the bubble, stops its stream and logs the lookup.
#[tauri::command]
pub fn close_bubble<R: Runtime>(app: AppHandle<R>) {
    lookup::close_active_lookup(&app, None);
}
