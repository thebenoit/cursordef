//! Lane C — global lookup shortcut, conflict reporting and Escape-while-visible registration,
//! on top of `tauri-plugin-global-shortcut`.

use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcut, Shortcut, ShortcutEvent, ShortcutState};

use crate::triggers::shortcut_error::{
    ShortcutError, classify_registration_failure, invalid_shortcut_error, unregistration_error,
};
use crate::triggers::shortcut_label::{current_platform_label_style, format_shortcut_label};

/// Default lookup shortcut on macOS (displayed "⌃⌥D").
pub const DEFAULT_LOOKUP_SHORTCUT_MACOS: &str = "Control+Alt+D";
/// Default lookup shortcut on Windows (displayed "Ctrl+Alt+D").
pub const DEFAULT_LOOKUP_SHORTCUT_WINDOWS: &str = "Control+Alt+D";
/// Default lookup shortcut for the platform this binary targets.
pub const DEFAULT_LOOKUP_SHORTCUT: &str = if cfg!(target_os = "macos") {
    DEFAULT_LOOKUP_SHORTCUT_MACOS
} else {
    DEFAULT_LOOKUP_SHORTCUT_WINDOWS
};
/// Escape, registered globally only while the bubble is visible.
pub const ESCAPE_SHORTCUT: &str = "Escape";

/// Registers the lookup shortcut; `on_trigger` runs once per key press (not on release).
///
/// Re-registering the same shortcut replaces the previous handler. When another app already
/// owns the combination, returns `ShortcutError::AlreadyTaken` so the user can be warned.
pub fn register_lookup_shortcut<R, F>(
    app: &AppHandle<R>,
    shortcut: &str,
    on_trigger: F,
) -> Result<(), ShortcutError>
where
    R: Runtime,
    F: Fn(&AppHandle<R>) + Send + Sync + 'static,
{
    replace_shortcut_handler(app, shortcut, on_trigger)
}

/// Releases the lookup shortcut (no-op when it is not registered).
pub fn unregister_lookup_shortcut<R: Runtime>(app: &AppHandle<R>, shortcut: &str) -> Result<(), ShortcutError> {
    unregister_if_registered(app, shortcut)
}

/// Label of a shortcut for the current platform, e.g. "⌃⌥D" or "Ctrl+Alt+D".
pub fn shortcut_label_for_display(shortcut: &str) -> String {
    format_shortcut_label(shortcut, current_platform_label_style())
}

/// Label of the default lookup shortcut (what `get_shortcut_label` returns until settings exist).
pub fn default_shortcut_label() -> String {
    shortcut_label_for_display(DEFAULT_LOOKUP_SHORTCUT)
}

/// Captures Escape globally while the bubble is shown; `on_escape` runs on each press.
///
/// If this fails (Escape owned by another app), only Escape-dismissal is lost: the caller
/// should keep the bubble open and rely on click-outside / re-trigger.
pub fn register_escape_while_bubble_visible<R, F>(app: &AppHandle<R>, on_escape: F) -> Result<(), ShortcutError>
where
    R: Runtime,
    F: Fn(&AppHandle<R>) + Send + Sync + 'static,
{
    replace_shortcut_handler(app, ESCAPE_SHORTCUT, on_escape)
}

/// Gives Escape back to the user's apps (no-op when it is not registered).
pub fn unregister_escape<R: Runtime>(app: &AppHandle<R>) -> Result<(), ShortcutError> {
    unregister_if_registered(app, ESCAPE_SHORTCUT)
}

/// True for the key-down half of a shortcut event; key-up is ignored.
pub fn is_shortcut_press(state: ShortcutState) -> bool {
    state == ShortcutState::Pressed
}

/// Parses, releases any previous registration, then registers `handler` for presses only.
fn replace_shortcut_handler<R, F>(app: &AppHandle<R>, shortcut: &str, handler: F) -> Result<(), ShortcutError>
where
    R: Runtime,
    F: Fn(&AppHandle<R>) + Send + Sync + 'static,
{
    let parsed = parse_shortcut(shortcut)?;
    let manager = global_shortcut_manager(app)?;
    // Our own earlier registration would otherwise be reported as "already registered".
    if manager.is_registered(parsed) {
        manager
            .unregister(parsed)
            .map_err(|error| unregistration_error(shortcut, &error.to_string()))?;
    }
    manager
        .on_shortcut(parsed, move |app_handle: &AppHandle<R>, _: &Shortcut, event: ShortcutEvent| {
            if is_shortcut_press(event.state) {
                handler(app_handle);
            }
        })
        .map_err(|error| classify_registration_failure(shortcut, &error.to_string()))
}

/// Unregisters the shortcut when this app currently holds it.
fn unregister_if_registered<R: Runtime>(app: &AppHandle<R>, shortcut: &str) -> Result<(), ShortcutError> {
    let parsed = parse_shortcut(shortcut)?;
    let manager = global_shortcut_manager(app)?;
    if !manager.is_registered(parsed) {
        return Ok(());
    }
    manager
        .unregister(parsed)
        .map_err(|error| unregistration_error(shortcut, &error.to_string()))
}

/// Parses an accelerator such as "Control+Alt+D" into the plugin's `Shortcut` type.
fn parse_shortcut(shortcut: &str) -> Result<Shortcut, ShortcutError> {
    if shortcut.trim().is_empty() {
        return Err(invalid_shortcut_error(shortcut, "raccourci vide"));
    }
    shortcut
        .parse::<Shortcut>()
        .map_err(|error| invalid_shortcut_error(shortcut, &error.to_string()))
}

/// Returns the plugin state, or an error instead of the plugin's panic when it is missing.
fn global_shortcut_manager<R: Runtime>(app: &AppHandle<R>) -> Result<&GlobalShortcut<R>, ShortcutError> {
    app.try_state::<GlobalShortcut<R>>()
        .map(|state| state.inner())
        .ok_or(ShortcutError::PluginNotRegistered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_shortcuts_are_control_alt_d_on_both_platforms() {
        assert_eq!(DEFAULT_LOOKUP_SHORTCUT_MACOS, "Control+Alt+D");
        assert_eq!(DEFAULT_LOOKUP_SHORTCUT_WINDOWS, "Control+Alt+D");
    }

    #[test]
    fn default_shortcut_label_matches_the_platform() {
        let expected = if cfg!(target_os = "macos") { "⌃⌥D" } else { "Ctrl+Alt+D" };
        assert_eq!(default_shortcut_label(), expected);
    }

    #[test]
    fn default_shortcuts_parse_with_the_plugin_parser() {
        assert!(parse_shortcut(DEFAULT_LOOKUP_SHORTCUT_MACOS).is_ok());
        assert!(parse_shortcut(DEFAULT_LOOKUP_SHORTCUT_WINDOWS).is_ok());
        assert!(parse_shortcut(ESCAPE_SHORTCUT).is_ok());
    }

    #[test]
    fn empty_shortcut_is_rejected_before_reaching_the_plugin() {
        assert!(matches!(parse_shortcut("   "), Err(ShortcutError::InvalidShortcut { .. })));
    }

    #[test]
    fn unknown_key_is_rejected_as_invalid() {
        assert!(matches!(
            parse_shortcut("Control+Alt+NotAKey"),
            Err(ShortcutError::InvalidShortcut { .. })
        ));
    }

    #[test]
    fn only_presses_trigger_handlers() {
        assert!(is_shortcut_press(ShortcutState::Pressed));
        assert!(!is_shortcut_press(ShortcutState::Released));
    }

    #[test]
    fn shortcut_label_for_display_uses_the_platform_style() {
        let expected = if cfg!(target_os = "macos") { "⇧⌘K" } else { "Ctrl+Shift+K" };
        assert_eq!(shortcut_label_for_display("CmdOrCtrl+Shift+K"), expected);
    }
}
