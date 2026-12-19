// Pure permission rules: what macOS must grant, and how to describe it.

import { describeInvokeError } from "./messages";
import type {
  PermissionRequestOutcome,
  PermissionRequirements,
  PermissionStatus,
  Platform,
  PrivacySettingsKind,
} from "./types";

/** Shown under the rows when everything required is granted. */
export const ALL_PERMISSIONS_GRANTED_MESSAGE = "Tout est autorisé.";

/** Shown while Accessibility is missing: the shortcut cannot read anything. */
export const ACCESSIBILITY_MISSING_MESSAGE =
  "Sans l'Accessibilité, le raccourci ne pourra pas lire ta sélection. Après l'avoir accordée, reviens ici : l'état se met à jour.";

/** Shown when only Screen Recording is missing: definitions still work, sometimes without context. */
export const SCREEN_RECORDING_MISSING_MESSAGE =
  "Sans l'Enregistrement de l'écran, cursordef définira le mot sans la phrase autour quand l'app ne la fournit pas. Si tu viens de l'accorder, quitte et rouvre cursordef pour que macOS en tienne compte.";

/** Decision 7A: Vision OCR runs on macOS, so Screen Recording is asked there; Windows asks nothing. */
export function permissionRequirementsFor(platform: Platform): PermissionRequirements {
  // OCR (and therefore Screen Recording) only exists on macOS.
  return { screenRecordingRequired: platform === "macos" };
}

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

/** "Continuer" needs Accessibility only: Screen Recording is optional and can be granted later. */
export function canContinuePermissionStep(status: PermissionStatus): boolean {
  // Without Accessibility the shortcut cannot read the selection at all.
  return status.accessibility;
}

/** French summary of what is still missing, most blocking permission first. */
export function describeMissingPermissions(missing: readonly PrivacySettingsKind[]): string {
  // Nothing missing: the user can continue.
  if (missing.length === 0) {
    return ALL_PERMISSIONS_GRANTED_MESSAGE;
  }
  // Accessibility blocks everything, so it wins over Screen Recording.
  if (missing.includes("accessibility")) {
    return ACCESSIBILITY_MISSING_MESSAGE;
  }
  return SCREEN_RECORDING_MISSING_MESSAGE;
}

/** Runs a permission prompt and turns its result or rejection into an outcome (never rejects). */
export async function settlePermissionRequest(request: () => Promise<boolean>): Promise<PermissionRequestOutcome> {
  try {
    // Only a literal `true` counts as granted.
    return (await request()) === true ? { kind: "granted" } : { kind: "denied" };
  } catch (error) {
    // The command itself failed (not registered, OS error…): keep its French message.
    return { kind: "failed", message: describeInvokeError(error) };
  }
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
