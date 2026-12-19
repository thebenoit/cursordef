//! Shortcut registration errors, with French messages the integrator can show to the user.

use crate::triggers::shortcut_label::{current_platform_label_style, format_shortcut_label};

/// Why a global shortcut could not be (un)registered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShortcutError {
    /// The accelerator string cannot be parsed (typo, unknown key).
    #[error("Le raccourci « {label} » n'est pas valide : {reason}")]
    InvalidShortcut { shortcut: String, label: String, reason: String },
    /// Another app (or the OS) already owns this key combination.
    #[error("Le raccourci {label} est déjà utilisé par une autre app. Choisis-en un autre.")]
    AlreadyTaken { shortcut: String, label: String },
    /// The OS refused the registration for another reason.
    #[error("Impossible d'activer le raccourci {label} : {reason}")]
    RegistrationFailed { shortcut: String, label: String, reason: String },
    /// The OS refused to release the shortcut.
    #[error("Impossible de désactiver le raccourci {label} : {reason}")]
    UnregistrationFailed { shortcut: String, label: String, reason: String },
    /// `tauri_plugin_global_shortcut` is not registered on the Tauri builder.
    #[error("Le module des raccourcis globaux n'est pas initialisé")]
    PluginNotRegistered,
}

/// Classification of a raw plugin/OS error message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegistrationFailureKind {
    Conflict,
    InvalidKey,
    Other,
}

/// Maps a registration error message from the plugin to a descriptive `ShortcutError`.
pub fn classify_registration_failure(shortcut: &str, error_message: &str) -> ShortcutError {
    let label = label_for(shortcut);
    let shortcut = shortcut.to_string();
    let reason = error_message.to_string();
    match failure_kind(error_message) {
        RegistrationFailureKind::Conflict => ShortcutError::AlreadyTaken { shortcut, label },
        RegistrationFailureKind::InvalidKey => ShortcutError::InvalidShortcut { shortcut, label, reason },
        RegistrationFailureKind::Other => ShortcutError::RegistrationFailed { shortcut, label, reason },
    }
}

/// Builds the error for an accelerator that failed to parse.
pub fn invalid_shortcut_error(shortcut: &str, reason: &str) -> ShortcutError {
    ShortcutError::InvalidShortcut {
        shortcut: shortcut.to_string(),
        label: label_for(shortcut),
        reason: reason.to_string(),
    }
}

/// Builds the error for a shortcut the OS refused to release.
pub fn unregistration_error(shortcut: &str, reason: &str) -> ShortcutError {
    ShortcutError::UnregistrationFailed {
        shortcut: shortcut.to_string(),
        label: label_for(shortcut),
        reason: reason.to_string(),
    }
}

/// Recognizes the messages produced by `global-hotkey` 0.8 on macOS and Windows.
fn failure_kind(error_message: &str) -> RegistrationFailureKind {
    let message = error_message.to_ascii_lowercase();
    // Windows: ERROR_HOTKEY_ALREADY_REGISTERED -> "HotKey already registered".
    // macOS: RegisterEventHotKey fails when the combination is reserved exclusively.
    if message.contains("already registered") || message.contains("registereventhotkey failed") {
        return RegistrationFailureKind::Conflict;
    }
    let invalid_markers = ["unknown scancode", "unknown vkcode", "couldn't recognize", "unexpected"];
    if invalid_markers.iter().any(|marker| message.contains(marker)) {
        return RegistrationFailureKind::InvalidKey;
    }
    RegistrationFailureKind::Other
}

/// User-facing label of the shortcut on the current platform (falls back to the raw text).
fn label_for(shortcut: &str) -> String {
    let label = format_shortcut_label(shortcut, current_platform_label_style());
    if label.is_empty() { shortcut.to_string() } else { label }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Label expected for "Control+Alt+D" on the host running the tests.
    fn default_label() -> String {
        format_shortcut_label("Control+Alt+D", current_platform_label_style())
    }

    #[test]
    fn windows_already_registered_is_a_conflict() {
        let error = classify_registration_failure(
            "Control+Alt+D",
            "HotKey already registered: HotKey { mods: ALT | CONTROL, key: KeyD, id: 1 }",
        );
        assert_eq!(
            error,
            ShortcutError::AlreadyTaken { shortcut: "Control+Alt+D".into(), label: default_label() }
        );
    }

    #[test]
    fn macos_register_event_hotkey_failure_is_a_conflict() {
        let error = classify_registration_failure(
            "Control+Alt+D",
            "Unable to register hotkey: RegisterEventHotKey failed for KeyD",
        );
        assert!(matches!(error, ShortcutError::AlreadyTaken { .. }));
    }

    #[test]
    fn unknown_key_codes_are_invalid_shortcuts() {
        let mac = classify_registration_failure("Alt+F24", "Unable to register hotkey: Unknown scancode for F24");
        let win = classify_registration_failure("Alt+F24", "Unable to register hotkey: Unknown VKCode for F24");
        assert!(matches!(mac, ShortcutError::InvalidShortcut { .. }));
        assert!(matches!(win, ShortcutError::InvalidShortcut { .. }));
    }

    #[test]
    fn parse_errors_are_invalid_shortcuts() {
        let error = classify_registration_failure(
            "Control+Alt+Foo",
            "Couldn't recognize \"Foo\" as a valid HotKey Code",
        );
        assert!(matches!(error, ShortcutError::InvalidShortcut { .. }));
    }

    #[test]
    fn other_os_errors_keep_their_reason() {
        let error = classify_registration_failure("Control+Alt+D", "Access is denied. (os error 5)");
        assert_eq!(
            error,
            ShortcutError::RegistrationFailed {
                shortcut: "Control+Alt+D".into(),
                label: default_label(),
                reason: "Access is denied. (os error 5)".into(),
            }
        );
    }

    #[test]
    fn classification_is_case_insensitive() {
        let error = classify_registration_failure("Control+Alt+D", "HOTKEY ALREADY REGISTERED");
        assert!(matches!(error, ShortcutError::AlreadyTaken { .. }));
    }

    #[test]
    fn conflict_message_is_french_and_names_the_shortcut() {
        let error = classify_registration_failure("Control+Alt+D", "already registered");
        let message = error.to_string();
        assert!(message.contains("déjà utilisé par une autre app"), "{message}");
        assert!(message.contains(&default_label()), "{message}");
    }

    #[test]
    fn empty_shortcut_label_falls_back_to_raw_text() {
        let error = invalid_shortcut_error("", "empty");
        assert_eq!(
            error,
            ShortcutError::InvalidShortcut { shortcut: String::new(), label: String::new(), reason: "empty".into() }
        );
    }

    #[test]
    fn unregistration_error_carries_label_and_reason() {
        let error = unregistration_error("Escape", "os error 1419");
        let ShortcutError::UnregistrationFailed { shortcut, reason, .. } = error else {
            panic!("unexpected variant");
        };
        assert_eq!((shortcut.as_str(), reason.as_str()), ("Escape", "os error 1419"));
    }

    #[test]
    fn plugin_missing_message_is_french() {
        assert_eq!(
            ShortcutError::PluginNotRegistered.to_string(),
            "Le module des raccourcis globaux n'est pas initialisé"
        );
    }
}
