// Typed wrappers around the Tauri commands used by the onboarding window.

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { parsePermissionStatus } from "./permissions";
import type { PermissionStatus, PrivacySettingsKind } from "./types";

/** Stores the key in the OS keychain; rejects with a French message. */
export function saveApiKey(key: string): Promise<void> {
  return invoke<void>("save_api_key", { key });
}

/** True when a key is already stored on this machine. */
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
export function requestAccessibilityPermission(): Promise<boolean> {
  return invoke<boolean>("request_accessibility_permission");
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
