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

/** Reply of `get_onboarding_start_step`: "permissions" after a macOS restart, else "privacy". */
export type OnboardingStartStep = Extract<StepId, "privacy" | "permissions">;

/** Which optional permissions the current build needs. */
export interface PermissionRequirements {
  /** True when the Vision OCR fallback runs, i.e. on macOS (decision 7A). */
  screenRecordingRequired: boolean;
}

/** How a "Autoriser" click ended: granted, still denied, or the command failed. */
export type PermissionRequestOutcome =
  | { kind: "granted" }
  | { kind: "denied" }
  | { kind: "failed"; message: string };
