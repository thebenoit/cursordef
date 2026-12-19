// Pure helpers turning command results into French text for the onboarding.

import type { Platform } from "./types";

/** Shown when a command fails without a usable message. */
export const GENERIC_ERROR_MESSAGE = "Une erreur inattendue est survenue. Réessaie.";

/** Shown in place of the shortcut when `get_shortcut_label` fails or is empty. */
export const SHORTCUT_FALLBACK_LABEL = "le raccourci configuré";

/** Extracts the French message from a rejected `invoke` (string, Error or `{ message }`). */
export function describeInvokeError(error: unknown): string {
  // Tauri commands returning `Result<_, String>` reject with the string itself.
  if (typeof error === "string") {
    return nonEmptyOrGeneric(error);
  }
  if (error instanceof Error) {
    return nonEmptyOrGeneric(error.message);
  }
  // Serialized Rust error enums may arrive as `{ message: "..." }`.
  if (typeof error === "object" && error !== null && "message" in error) {
    const message = (error as { message: unknown }).message;
    return typeof message === "string" ? nonEmptyOrGeneric(message) : GENERIC_ERROR_MESSAGE;
  }
  return GENERIC_ERROR_MESSAGE;
}

/** Trimmed text, or the generic message when blank. */
function nonEmptyOrGeneric(text: string): string {
  const trimmed = text.trim();
  return trimmed.length > 0 ? trimmed : GENERIC_ERROR_MESSAGE;
}

/** Splits a shortcut label into keys: "Ctrl+Alt+D" → [Ctrl, Alt, D], "⌃⌥D" → [⌃, ⌥, D]. */
export function splitShortcutLabel(label: string): string[] {
  const trimmed = label.trim();
  if (trimmed.length === 0) {
    return [];
  }
  if (!trimmed.includes("+")) {
    // macOS symbol style: one glyph per key (Array.from keeps multi-byte symbols whole).
    return Array.from(trimmed);
  }
  return splitPlusSeparatedLabel(trimmed);
}

/** Splits "Ctrl+Alt+D"; a trailing "++" means the "+" key itself. */
function splitPlusSeparatedLabel(label: string): string[] {
  const endsWithPlusKey = label.endsWith("++");
  const body = endsWithPlusKey ? label.slice(0, -2) : label;
  const keys = body.split("+").map((key) => key.trim()).filter((key) => key.length > 0);
  return endsWithPlusKey ? [...keys, "+"] : keys;
}

/** Label to show for the shortcut, falling back when Rust returned nothing usable. */
export function displayableShortcutLabel(label: string | null): string {
  if (label === null || label.trim().length === 0) {
    return SHORTCUT_FALLBACK_LABEL;
  }
  return label.trim();
}

/** Where the tray icon lives, in the user's words. */
export function trayLocationLabel(platform: Platform): string {
  return platform === "macos" ? "la barre des menus" : "la zone de notification";
}
