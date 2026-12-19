// Pure helpers turning command results into French text for the onboarding.

import type { FeedbackTone } from "./dom";
import type { PermissionRequestOutcome, Platform, PrivacySettingsKind } from "./types";

/** Feedback text and tone shown under a permission row. */
export interface PermissionFeedback {
  text: string;
  tone: FeedbackTone;
}

/** Name of each pane under Réglages Système › Confidentialité et sécurité. */
export const PRIVACY_PANE_NAMES: Readonly<Record<PrivacySettingsKind, string>> = {
  accessibility: "Accessibilité",
  screen_recording: "Enregistrement de l'écran",
};

/** Feedback after "Autoriser" was granted, per permission. */
const GRANTED_MESSAGES: Readonly<Record<PrivacySettingsKind, string>> = {
  accessibility: "Accessibilité autorisée.",
  screen_recording: "Enregistrement de l'écran autorisé. Si macOS te le propose, quitte et rouvre cursordef pour l'activer.",
};

/** Feedback after "Autoriser" when the permission is still missing, per permission. */
const DENIED_MESSAGES: Readonly<Record<PrivacySettingsKind, string>> = {
  accessibility: "Pas encore autorisée. Active cursordef avec « Ouvrir les réglages », puis reviens ici.",
  screen_recording:
    "Pas encore autorisé. Accepte la demande de macOS si elle s'affiche, sinon active cursordef avec « Ouvrir les réglages ». macOS peut ensuite demander de rouvrir l'app.",
};

/** French feedback for the result of an "Autoriser" click. */
export function describePermissionRequestOutcome(
  kind: PrivacySettingsKind,
  outcome: PermissionRequestOutcome,
): PermissionFeedback {
  switch (outcome.kind) {
    case "granted":
      return { text: GRANTED_MESSAGES[kind], tone: "success" };
    case "denied":
      return { text: DENIED_MESSAGES[kind], tone: "info" };
    case "failed":
      // The prompt could not be shown: point to the manual path.
      return { text: `Impossible de demander l'autorisation : ${asSentence(outcome.message)} Utilise « Ouvrir les réglages ».`, tone: "error" };
  }
}

/** French feedback when System Settings could not be opened: give the path to follow by hand. */
export function describeOpenSettingsFailure(kind: PrivacySettingsKind, message: string): PermissionFeedback {
  const path = `Réglages Système › Confidentialité et sécurité › ${PRIVACY_PANE_NAMES[kind]}`;
  return { text: `Impossible d'ouvrir les réglages : ${asSentence(message)} Ouvre ${path}.`, tone: "error" };
}

/** Trims `text` and ends it with a period unless it already ends with punctuation. */
function asSentence(text: string): string {
  const trimmed = text.trim();
  // An empty message falls back to the generic one, which is already a sentence.
  if (trimmed.length === 0) {
    return GENERIC_ERROR_MESSAGE;
  }
  return /[.!?…]$/.test(trimmed) ? trimmed : `${trimmed}.`;
}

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
