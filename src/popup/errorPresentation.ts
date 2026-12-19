// Maps capture/AI errors to what the bubble shows, per the v1 design error table.
// Pure module: no Tauri or DOM access.

import type { AiErrorCode, CaptureErrorCode } from "./contract";

/** Buttons the bubble can offer next to an error. */
export type BubbleActionId = "retry" | "regenerate" | "open_settings";

/** How one error is presented: hidden silently, or a message with optional buttons. */
export type ErrorPresentation =
  | { visibility: "hide" }
  | { visibility: "show"; message: string; actions: BubbleActionId[] };

/** French texts shown to the user (exact wording from the design document). */
export const MESSAGES = {
  selectionTooLong: "Sélection trop longue",
  unreadable: "Impossible de lire la sélection dans cette app",
  offline: "Pas de connexion",
  invalidKey: "Clé IA invalide",
  rateLimited: "Limite atteinte, réessaie dans un moment",
  providerUnavailable: "Le fournisseur IA ne répond pas",
  streamInterrupted: "Flux interrompu",
  emptyResponse: "Réponse vide",
  missingKey: "Ajoute ta clé IA",
  unexpected: "Erreur inattendue",
} as const;

/** Labels of the action buttons. */
export const ACTION_LABELS: Record<BubbleActionId, string> = {
  retry: "Réessayer",
  regenerate: "Régénérer",
  open_settings: "Ouvrir les réglages",
};

/** French names of the macOS permissions reported by `CaptureError::PermissionMissing`. */
const PERMISSION_LABELS: Record<string, string> = {
  accessibility: "Accessibilité",
  screen_recording: "Enregistrement de l'écran",
};

/** Shorthand for a visible error. */
function show(message: string, actions: BubbleActionId[] = []): ErrorPresentation {
  return { visibility: "show", message, actions };
}

/** Shorthand for a silently hidden bubble. */
const HIDE: ErrorPresentation = { visibility: "hide" };

/** Returns the French label of a permission kind, or the raw kind when unknown. */
export function permissionLabel(kind: string): string {
  const normalized = kind.trim().toLowerCase().replace(/[\s-]+/g, "_");
  return PERMISSION_LABELS[normalized] ?? (kind.trim() || "système");
}

/** Builds the missing-permission message, e.g. « Permission requise : Accessibilité ». */
export function permissionMissingMessage(kind: string): string {
  return `Permission requise : ${permissionLabel(kind)}`;
}

/** Presentation of a capture failure (bubble://show with capture_error set). */
export function presentCaptureError(error: CaptureErrorCode): ErrorPresentation {
  // The only object-shaped variant carries the permission kind.
  if (typeof error === "object") {
    return show(permissionMissingMessage(error.PermissionMissing), ["open_settings"]);
  }
  switch (error) {
    case "NothingSelected":
    case "PasswordField":
    case "ExcludedApp":
      return HIDE;
    case "SelectionTooLong":
      return show(MESSAGES.selectionTooLong);
    case "Unreadable":
      return show(MESSAGES.unreadable);
    case "Unknown":
      return show(MESSAGES.unreadable);
  }
}

/** Presentation of an AI failure (definition://event with kind "failed"). */
export function presentAiError(error: AiErrorCode): ErrorPresentation {
  switch (error) {
    case "MissingKey":
      return show(MESSAGES.missingKey, ["open_settings"]);
    case "Offline":
    case "Timeout":
      return show(MESSAGES.offline, ["retry"]);
    case "InvalidKey":
      return show(MESSAGES.invalidKey, ["open_settings"]);
    case "RateLimited":
      return show(MESSAGES.rateLimited);
    case "ProviderUnavailable":
      return show(MESSAGES.providerUnavailable, ["retry"]);
    case "StreamInterrupted":
      return show(MESSAGES.streamInterrupted, ["retry"]);
    case "EmptyResponse":
      return show(MESSAGES.emptyResponse, ["regenerate"]);
    case "Unknown":
      return show(MESSAGES.unexpected, ["retry"]);
  }
}
