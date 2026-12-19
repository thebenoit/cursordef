//! Tauri commands called by the bubble (`src/popup/commands.ts`) and onboarding
//! (`src/onboarding/api.ts`). Names are fixed by the frontends; errors are French strings.

use tauri::{AppHandle, Manager, Runtime, State};

use crate::app::clipboard::copy_text_to_clipboard;
use crate::app::feature_flags::FeatureFlags;
use crate::app::lookup;
use crate::app::onboarding_resume::{OnboardingResumeState, OnboardingStartStep};
use crate::app::onboarding_window::show_onboarding_window;
use crate::app::permissions::{self, PermissionStatus};
use crate::app::privacy_settings::{self, parse_privacy_settings_kind};
use crate::app::screen_recording_marker::{
    forget_screen_recording_request_or_log, remember_screen_recording_request_or_log,
};
use crate::app::state::AppState;
use crate::domain::Rating;
use crate::secrets;
use crate::triggers::hotkey::default_shortcut_label;

// --- Onboarding ---

/// Status of API key availability for the onboarding/settings UI.
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyStatus {
    /// True when the user saved their own key in the OS keychain.
    pub has_user_key: bool,
    /// True when this build includes a bundled default key.
    pub has_default_key: bool,
}

/// Stores the API key in the OS keychain (blocking call kept off the main thread).
#[tauri::command]
pub async fn save_api_key(key: String) -> Result<(), String> {
    let saved = tauri::async_runtime::spawn_blocking(move || secrets::save_api_key(&key)).await;
    match saved {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(error) => Err(format!("Enregistrement de la clé interrompu ({error}).")),
    }
}

/// Removes the user's own API key from the OS keychain (falls back to bundled default if any).
#[tauri::command]
pub async fn delete_api_key() -> Result<(), String> {
    let deleted = tauri::async_runtime::spawn_blocking(secrets::delete_api_key).await;
    match deleted {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(error) => Err(format!("Suppression de la clé interrompue ({error}).")),
    }
}

/// Returns whether a user key and/or bundled default key is available.
#[tauri::command]
pub async fn get_api_key_status() -> ApiKeyStatus {
    let has_user_key = tauri::async_runtime::spawn_blocking(secrets::has_user_api_key)
        .await
        .unwrap_or(false);
    ApiKeyStatus {
        has_user_key,
        has_default_key: secrets::has_bundled_default_api_key(),
    }
}

/// True when an effective key is available (user key or bundled default).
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
/// Not granted yet: remembers the request so onboarding reopens after the restart macOS
/// usually requires (Windows always reports granted, so it never writes the marker).
#[tauri::command]
pub fn request_screen_recording_permission<R: Runtime>(app: AppHandle<R>) -> bool {
    let granted = permissions::request_screen_recording_permission();
    if !granted {
        remember_screen_recording_request_or_log(&app);
    }
    granted
}

/// Step the onboarding page opens at: "privacy", or "permissions" after a macOS restart.
#[tauri::command]
pub fn get_onboarding_start_step(state: State<'_, OnboardingResumeState>) -> OnboardingStartStep {
    state.start_step()
}

/// "Plus tard" on the permissions step: stop reopening onboarding at the next launches.
#[tauri::command]
pub fn forget_screen_recording_request<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, OnboardingResumeState>,
) {
    // A page reload must not jump back to the step the user just postponed.
    state.set_start_step(OnboardingStartStep::Privacy);
    forget_screen_recording_request_or_log(&app);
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

/// Returns the currently active remote/cached feature flags.
#[tauri::command]
pub fn get_feature_flags<R: Runtime>(app: AppHandle<R>) -> FeatureFlags {
    app.state::<AppState>().feature_flags.snapshot()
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

/// "Plus simple": streams the same lookup again in simpler terms (same lookup id).
#[tauri::command]
pub fn explain_simpler<R: Runtime>(app: AppHandle<R>, lookup_id: u64) -> Result<(), String> {
    lookup::explain_simpler(&app, lookup_id)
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
