// Pure permission rules: what macOS must grant, and how to describe it.

import type {
  PermissionRequirements,
  PermissionStatus,
  Platform,
  PrivacySettingsKind,
} from "./types";

/** v1 default: no OCR fallback yet, so Screen Recording is not requested. */
export const DEFAULT_PERMISSION_REQUIREMENTS: PermissionRequirements = {
  screenRecordingRequired: false,
};

/** Only macOS has an onboarding permission step. */
export function isPermissionStepNeeded(platform: Platform): boolean {
  return platform === "macos";
}

/** Permissions still missing, in the order they should be granted. */
export function missingPermissions(
  status: PermissionStatus,
  requirements: PermissionRequirements,
): PrivacySettingsKind[] {
  const missing: PrivacySettingsKind[] = [];
  // Accessibility is always required to read the selection.
  if (!status.accessibility) {
    missing.push("accessibility");
  }
  if (requirements.screenRecordingRequired && !status.screenRecording) {
    missing.push("screen_recording");
  }
  return missing;
}

/** True when nothing required is missing. */
export function arePermissionsSatisfied(
  status: PermissionStatus,
  requirements: PermissionRequirements,
): boolean {
  return missingPermissions(status, requirements).length === 0;
}

/** French badge text for a permission state. */
export function permissionStateLabel(granted: boolean): string {
  return granted ? "Autorisée" : "Non autorisée";
}

/** Validates the raw `get_permission_status` payload; `null` if it is malformed. */
export function parsePermissionStatus(raw: unknown): PermissionStatus | null {
  if (typeof raw !== "object" || raw === null) {
    return null;
  }
  const candidate = raw as Record<string, unknown>;
  // Every field must have the exact expected type.
  const hasValidPlatform = candidate.platform === "macos" || candidate.platform === "windows";
  const hasValidFlags =
    typeof candidate.accessibility === "boolean" && typeof candidate.screenRecording === "boolean";
  if (!hasValidPlatform || !hasValidFlags) {
    return null;
  }
  return {
    platform: candidate.platform as Platform,
    accessibility: candidate.accessibility as boolean,
    screenRecording: candidate.screenRecording as boolean,
  };
}

/** Fallback when Rust cannot be asked: guess the platform from the WebView user agent. */
export function detectPlatformFromUserAgent(userAgent: string): Platform {
  return /Mac/i.test(userAgent) ? "macos" : "windows";
}
