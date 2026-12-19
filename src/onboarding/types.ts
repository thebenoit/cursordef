// Shared onboarding types, mirroring the Tauri command contract.

/** Desktop platform reported by `get_permission_status`. */
export type Platform = "macos" | "windows";

/** Payload of `get_permission_status`. */
export interface PermissionStatus {
  platform: Platform;
  accessibility: boolean;
  screenRecording: boolean;
}

/** `kind` argument of `open_privacy_settings`. */
export type PrivacySettingsKind = "accessibility" | "screen_recording";

/** Identifier of each onboarding screen. */
export type StepId = "privacy" | "apiKey" | "permissions" | "done";

/** Which optional permissions the current build needs. */
export interface PermissionRequirements {
  /** True only when the OCR fallback is enabled (design: asked only if the probe keeps OCR). */
  screenRecordingRequired: boolean;
}
