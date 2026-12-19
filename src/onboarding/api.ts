// Typed wrappers around the Tauri commands used by the onboarding window.

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { parsePermissionStatus } from "./permissions";
import { parseOnboardingStartStep } from "./steps";
import type { OnboardingStartStep, PermissionStatus, PrivacySettingsKind } from "./types";

/** API key availability reported by Rust. */
export interface ApiKeyStatus {
  hasUserKey: boolean;
  hasDefaultKey: boolean;
}

/** Stores the key in the OS keychain; rejects with a French message. */
export function saveApiKey(key: string): Promise<void> {
  return invoke<void>("save_api_key", { key });
}

/** Removes the user's own key from the OS keychain; rejects with a French message. */
export function deleteApiKey(): Promise<void> {
  return invoke<void>("delete_api_key");
}

/** Reports whether the user saved their own key and whether a default key is bundled. */
export function getApiKeyStatus(): Promise<ApiKeyStatus> {
  return invoke<ApiKeyStatus>("get_api_key_status");
}

/** True when a key is already stored on this machine (user key or bundled default). */
export function hasApiKey(): Promise<boolean> {
  return invoke<boolean>("has_api_key");
}

/** Current permission state; rejects if Rust returns an unexpected shape. */
export async function getPermissionStatus(): Promise<PermissionStatus> {
  const status = parsePermissionStatus(await invoke<unknown>("get_permission_status"));
  if (status === null) {
    throw new Error("Réponse inattendue lors de la vérification des autorisations.");
  }
  return status;
}

/** Shows the macOS Accessibility prompt; resolves to whether it is granted now. */
export async function requestAccessibilityPermission(): Promise<boolean> {
  return expectBooleanReply(await invoke<unknown>("request_accessibility_permission"));
}

/**
 * Shows the macOS Screen Recording prompt; resolves to whether it is granted now.
 * macOS may only report `true` after the app is restarted.
 */
export async function requestScreenRecordingPermission(): Promise<boolean> {
  return expectBooleanReply(await invoke<unknown>("request_screen_recording_permission"));
}

/** Step to open at: "permissions" after a macOS restart with Screen Recording pending. */
export async function getOnboardingStartStep(): Promise<OnboardingStartStep> {
  return parseOnboardingStartStep(await invoke<unknown>("get_onboarding_start_step"));
}

/** "Plus tard": stop reopening onboarding at the permissions step on later launches. */
export function forgetScreenRecordingRequest(): Promise<void> {
  return invoke<void>("forget_screen_recording_request");
}

/** Rejects with a French message when a permission command does not return a boolean. */
function expectBooleanReply(reply: unknown): boolean {
  if (typeof reply !== "boolean") {
    throw new Error("Réponse inattendue lors de la demande d'autorisation.");
  }
  return reply;
}

/** Opens the matching pane of the OS privacy settings. */
export function openPrivacySettings(kind: PrivacySettingsKind): Promise<void> {
  return invoke<void>("open_privacy_settings", { kind });
}

/** Human-readable global shortcut, e.g. "⌃⌥D" or "Ctrl+Alt+D". */
export function getShortcutLabel(): Promise<string> {
  return invoke<string>("get_shortcut_label");
}

/** Hides this window (needs the `core:window:allow-hide` capability). */
export function hideOnboardingWindow(): Promise<void> {
  return getCurrentWindow().hide();
}
