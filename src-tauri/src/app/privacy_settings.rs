//! Opens the OS privacy settings pane matching a missing permission.

use std::process::Command;

/// Pane requested by onboarding (`kind` argument of `open_privacy_settings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacySettingsKind {
    Accessibility,
    ScreenRecording,
}

/// macOS System Settings > Privacy > Accessibility.
pub const MACOS_ACCESSIBILITY_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
/// macOS System Settings > Privacy > Screen Recording.
pub const MACOS_SCREEN_RECORDING_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
/// Windows Settings > Privacy (no per-permission pane is needed on Windows).
pub const WINDOWS_PRIVACY_SETTINGS_URL: &str = "ms-settings:privacy";

/// Parses the `kind` sent by onboarding; unknown values get a French error.
pub fn parse_privacy_settings_kind(raw_kind: &str) -> Result<PrivacySettingsKind, String> {
    match raw_kind {
        "accessibility" => Ok(PrivacySettingsKind::Accessibility),
        "screen_recording" => Ok(PrivacySettingsKind::ScreenRecording),
        other => Err(format!("Réglage de confidentialité inconnu : « {other} »")),
    }
}

/// macOS settings URL of a pane.
pub fn macos_settings_url(kind: PrivacySettingsKind) -> &'static str {
    match kind {
        PrivacySettingsKind::Accessibility => MACOS_ACCESSIBILITY_SETTINGS_URL,
        PrivacySettingsKind::ScreenRecording => MACOS_SCREEN_RECORDING_SETTINGS_URL,
    }
}

/// macOS: `open <url>`; waits for `open` (it returns at once) and checks its exit status.
#[cfg(target_os = "macos")]
pub fn open_privacy_settings(kind: PrivacySettingsKind) -> Result<(), String> {
    let status = Command::new("open")
        .arg(macos_settings_url(kind))
        .status()
        .map_err(|error| settings_open_error(&error.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(settings_open_error(&status.to_string()))
    }
}

/// Windows: `explorer <url>`; explorer's exit code is meaningless, so only the spawn is checked.
#[cfg(not(target_os = "macos"))]
pub fn open_privacy_settings(_kind: PrivacySettingsKind) -> Result<(), String> {
    Command::new("explorer")
        .arg(WINDOWS_PRIVACY_SETTINGS_URL)
        .spawn()
        .map(|_| ())
        .map_err(|error| settings_open_error(&error.to_string()))
}

/// French error shown by onboarding when the settings cannot be opened.
fn settings_open_error(reason: &str) -> String {
    format!("Impossible d'ouvrir les réglages de confidentialité ({reason}).")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_kinds_parse() {
        assert_eq!(
            parse_privacy_settings_kind("accessibility"),
            Ok(PrivacySettingsKind::Accessibility)
        );
        assert_eq!(
            parse_privacy_settings_kind("screen_recording"),
            Ok(PrivacySettingsKind::ScreenRecording)
        );
    }

    #[test]
    fn unknown_or_differently_cased_kinds_are_rejected_in_french() {
        let error = parse_privacy_settings_kind("screenRecording").unwrap_err();
        assert!(error.contains("inconnu"));
        assert!(parse_privacy_settings_kind("").is_err());
        assert!(parse_privacy_settings_kind("Accessibility").is_err());
    }

    #[test]
    fn macos_urls_target_the_right_panes() {
        assert!(
            macos_settings_url(PrivacySettingsKind::Accessibility)
                .ends_with("Privacy_Accessibility")
        );
        assert!(
            macos_settings_url(PrivacySettingsKind::ScreenRecording)
                .ends_with("Privacy_ScreenCapture")
        );
    }

    #[test]
    fn windows_url_is_the_privacy_page() {
        assert_eq!(WINDOWS_PRIVACY_SETTINGS_URL, "ms-settings:privacy");
    }
}
