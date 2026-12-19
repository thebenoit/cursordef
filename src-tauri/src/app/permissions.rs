//! OS permissions shown by onboarding (macOS Accessibility and Screen Recording).
//! Windows needs neither, so both are reported as granted there.

use serde::Serialize;

use crate::capture::ocr::has_screen_recording_permission;

/// Payload of `get_permission_status` (camelCase, as `src/onboarding/permissions.ts` expects).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionStatus {
    /// "macos" or "windows".
    pub platform: &'static str,
    pub accessibility: bool,
    pub screen_recording: bool,
}

/// Platform name understood by the onboarding window.
pub const CURRENT_PLATFORM_NAME: &str = if cfg!(target_os = "macos") {
    "macos"
} else {
    "windows"
};

/// Current state of both permissions, without prompting.
pub fn current_permission_status() -> PermissionStatus {
    PermissionStatus {
        platform: CURRENT_PLATFORM_NAME,
        accessibility: is_accessibility_granted(),
        screen_recording: has_screen_recording_permission(),
    }
}

/// macOS: Accessibility granted to this app (no prompt).
#[cfg(target_os = "macos")]
pub fn is_accessibility_granted() -> bool {
    // SAFETY: plain query without arguments.
    unsafe { objc2_application_services::AXIsProcessTrusted() }
}

/// Other platforms: no Accessibility gate.
#[cfg(not(target_os = "macos"))]
pub fn is_accessibility_granted() -> bool {
    true
}

/// macOS: shows the system Accessibility prompt; returns whether it is granted right now.
#[cfg(target_os = "macos")]
pub fn request_accessibility_permission() -> bool {
    use objc2_application_services::{AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt};
    use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};

    // SAFETY: immutable framework constant.
    let prompt_key: &CFString = unsafe { kAXTrustedCheckOptionPrompt };
    let options =
        CFDictionary::<CFString, CFBoolean>::from_slices(&[prompt_key], &[CFBoolean::new(true)]);
    // SAFETY: `options` is a valid CFDictionary of CFString -> CFBoolean, alive for the call.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

/// Other platforms: nothing to request.
#[cfg(not(target_os = "macos"))]
pub fn request_accessibility_permission() -> bool {
    true
}

/// macOS: shows the Screen Recording prompt (first call only); returns whether it is granted.
#[cfg(target_os = "macos")]
pub fn request_screen_recording_permission() -> bool {
    objc2_core_graphics::CGRequestScreenCaptureAccess()
}

/// Other platforms: nothing to request.
#[cfg(not(target_os = "macos"))]
pub fn request_screen_recording_permission() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_serializes_in_camel_case() {
        let status = PermissionStatus {
            platform: "macos",
            accessibility: true,
            screen_recording: false,
        };
        let expected =
            json!({"platform": "macos", "accessibility": true, "screenRecording": false});
        assert_eq!(serde_json::to_value(&status).unwrap(), expected);
    }

    #[test]
    fn platform_name_is_one_the_onboarding_accepts() {
        assert!(CURRENT_PLATFORM_NAME == "macos" || CURRENT_PLATFORM_NAME == "windows");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn windows_reports_every_permission_as_granted() {
        let status = current_permission_status();
        assert!(status.accessibility && status.screen_recording);
        assert!(request_accessibility_permission());
        assert!(request_screen_recording_permission());
    }
}
