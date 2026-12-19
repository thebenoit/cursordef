import { describe, expect, it } from "vitest";
import type { AiErrorCode, CaptureErrorCode } from "./contract";
import {
  ACTION_LABELS,
  permissionLabel,
  permissionMissingMessage,
  presentAiError,
  presentCaptureError,
  type BubbleActionId,
  type ErrorPresentation,
} from "./errorPresentation";

/** Expected visible presentation. */
function shown(message: string, actions: BubbleActionId[] = []): ErrorPresentation {
  return { visibility: "show", message, actions };
}

describe("presentCaptureError", () => {
  // The three silent capture errors hide the bubble without a message.
  it.each<CaptureErrorCode>(["NothingSelected", "PasswordField", "ExcludedApp"])("hides silently for %s", (error) => {
    expect(presentCaptureError(error)).toEqual({ visibility: "hide" });
  });

  // Visible capture errors carry the exact French message and no button.
  it.each<[CaptureErrorCode, ErrorPresentation]>([
    ["SelectionTooLong", shown("Sélection trop longue")],
    ["Unreadable", shown("Impossible de lire la sélection dans cette app")],
    ["Unknown", shown("Impossible de lire la sélection dans cette app")],
  ])("shows %s", (error, expected) => {
    expect(presentCaptureError(error)).toEqual(expected);
  });

  // A missing accessibility permission points to the settings.
  it("shows the accessibility permission with an open_settings button", () => {
    expect(presentCaptureError({ PermissionMissing: "accessibility" })).toEqual(
      shown("Permission requise : Accessibilité", ["open_settings"]),
    );
  });

  // A missing screen recording permission points to the settings.
  it("shows the screen recording permission with an open_settings button", () => {
    expect(presentCaptureError({ PermissionMissing: "screen_recording" })).toEqual(
      shown("Permission requise : Enregistrement de l'écran", ["open_settings"]),
    );
  });
});

describe("presentAiError", () => {
  // Every AI error maps to its exact French message and buttons.
  it.each<[AiErrorCode, ErrorPresentation]>([
    ["MissingKey", shown("Ajoute ta clé IA", ["open_settings"])],
    ["Offline", shown("Pas de connexion", ["retry"])],
    ["Timeout", shown("Pas de connexion", ["retry"])],
    ["InvalidKey", shown("Clé IA invalide", ["open_settings"])],
    ["RateLimited", shown("Limite atteinte, réessaie dans un moment")],
    ["ProviderUnavailable", shown("Le fournisseur IA ne répond pas", ["retry"])],
    ["StreamInterrupted", shown("Flux interrompu", ["retry"])],
    ["EmptyResponse", shown("Réponse vide", ["regenerate"])],
    ["Unknown", shown("Erreur inattendue", ["retry"])],
  ])("presents %s", (error, expected) => {
    expect(presentAiError(error)).toEqual(expected);
  });

  // No AI error is ever silent.
  it("never hides the bubble for an AI error", () => {
    const errors: AiErrorCode[] = [
      "MissingKey", "Offline", "Timeout", "InvalidKey", "RateLimited",
      "ProviderUnavailable", "StreamInterrupted", "EmptyResponse", "Unknown",
    ];
    for (const error of errors) {
      expect(presentAiError(error).visibility).toBe("show");
    }
  });

  // Each call returns a fresh actions array, so callers cannot corrupt shared state.
  it("returns independent action arrays", () => {
    const first = presentAiError("Offline");
    const second = presentAiError("Offline");
    if (first.visibility !== "show" || second.visibility !== "show") throw new Error("expected visible errors");
    expect(first.actions).not.toBe(second.actions);
  });
});

describe("permissionLabel", () => {
  // Known kinds get their French name, whatever the case, spacing or separator.
  it.each([
    ["accessibility", "Accessibilité"],
    ["Accessibility", "Accessibilité"],
    ["  ACCESSIBILITY  ", "Accessibilité"],
    ["screen_recording", "Enregistrement de l'écran"],
    ["screen-recording", "Enregistrement de l'écran"],
    ["Screen Recording", "Enregistrement de l'écran"],
  ])("labels %j as %j", (kind, expected) => {
    expect(permissionLabel(kind)).toBe(expected);
  });

  // Unknown kinds are shown raw, trimmed.
  it("shows an unknown kind as-is, trimmed", () => {
    expect(permissionLabel("  microphone ")).toBe("microphone");
  });

  // Blank kinds fall back to a generic word.
  it.each(["", "   "])("falls back to « système » for %j", (kind) => {
    expect(permissionLabel(kind)).toBe("système");
  });
});

describe("permissionMissingMessage", () => {
  // The message uses the French typographic space before the colon.
  it("builds the full message", () => {
    expect(permissionMissingMessage("accessibility")).toBe("Permission requise : Accessibilité");
    expect(permissionMissingMessage("")).toBe("Permission requise : système");
  });
});

describe("ACTION_LABELS", () => {
  // Button labels are the exact French words of the design.
  it("labels every action", () => {
    expect(ACTION_LABELS).toEqual({
      retry: "Réessayer",
      regenerate: "Régénérer",
      open_settings: "Ouvrir les réglages",
    });
  });
});
