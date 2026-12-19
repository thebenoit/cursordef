import { describe, expect, it } from "vitest";
import {
  GENERIC_ERROR_MESSAGE,
  PRIVACY_PANE_NAMES,
  SHORTCUT_FALLBACK_LABEL,
  describeInvokeError,
  describeOpenSettingsFailure,
  describePermissionRequestOutcome,
  displayableShortcutLabel,
  splitShortcutLabel,
  trayLocationLabel,
} from "./messages";

describe("describeInvokeError", () => {
  // A rejected string is used trimmed.
  it("uses a string error", () => {
    expect(describeInvokeError("  Clé refusée  ")).toBe("Clé refusée");
  });

  // An Error's message is used.
  it("uses an Error message", () => {
    expect(describeInvokeError(new Error("Trousseau verrouillé"))).toBe("Trousseau verrouillé");
  });

  // A { message } object's message is used.
  it("uses a { message } object", () => {
    expect(describeInvokeError({ message: "Pas de réseau" })).toBe("Pas de réseau");
  });

  // Blank messages fall back to the generic one.
  it.each(["", "   ", new Error(""), new Error("  "), { message: "" }, { message: " \n " }])(
    "falls back for the blank error %j",
    (error) => {
      expect(describeInvokeError(error)).toBe(GENERIC_ERROR_MESSAGE);
    },
  );

  // Unknown shapes fall back to the generic one.
  it.each([null, undefined, 42, true, {}, { message: 42 }, { message: null }, { error: "x" }, ["x"]])(
    "falls back for the unknown error %j",
    (error) => {
      expect(describeInvokeError(error)).toBe(GENERIC_ERROR_MESSAGE);
    },
  );
});

describe("splitShortcutLabel", () => {
  // Each case: label → keys.
  it.each<[string, string[]]>([
    ["⌃⌥D", ["⌃", "⌥", "D"]],
    ["Ctrl+Alt+D", ["Ctrl", "Alt", "D"]],
    ["Ctrl++", ["Ctrl", "+"]],
    ["", []],
    ["   ", []],
    [" Ctrl + D ", ["Ctrl", "D"]],
    ["D", ["D"]],
    ["Ctrl+Alt++", ["Ctrl", "Alt", "+"]],
    ["Ctrl++D", ["Ctrl", "D"]],
  ])("splits %j into %j", (label, expected) => {
    expect(splitShortcutLabel(label)).toEqual(expected);
  });

  // Symbols outside the BMP stay whole.
  it("keeps multi-byte glyphs whole", () => {
    expect(splitShortcutLabel("⌘🅳")).toEqual(["⌘", "🅳"]);
  });
});

describe("displayableShortcutLabel", () => {
  // A usable label is trimmed; a missing or blank one falls back.
  it("trims or falls back", () => {
    expect(displayableShortcutLabel(" ⌃⌥D ")).toBe("⌃⌥D");
    expect(displayableShortcutLabel(null)).toBe(SHORTCUT_FALLBACK_LABEL);
    expect(displayableShortcutLabel("  ")).toBe(SHORTCUT_FALLBACK_LABEL);
  });
});

describe("describePermissionRequestOutcome", () => {
  // Granted is a success, with the restart hint for Screen Recording.
  it("describes granted", () => {
    expect(describePermissionRequestOutcome("accessibility", { kind: "granted" })).toEqual({
      text: "Accessibilité autorisée.",
      tone: "success",
    });
    const screen = describePermissionRequestOutcome("screen_recording", { kind: "granted" });
    expect(screen.tone).toBe("success");
    expect(screen.text).toContain("Enregistrement de l'écran autorisé.");
  });

  // Denied is informational and points to the settings button.
  it.each(["accessibility", "screen_recording"] as const)("describes denied for %s", (kind) => {
    const feedback = describePermissionRequestOutcome(kind, { kind: "denied" });
    expect(feedback.tone).toBe("info");
    expect(feedback.text).toContain("« Ouvrir les réglages »");
  });

  // A failure keeps the message as a sentence.
  it("describes a failure, adding the final period", () => {
    expect(describePermissionRequestOutcome("accessibility", { kind: "failed", message: " Commande inconnue " })).toEqual({
      text: "Impossible de demander l'autorisation : Commande inconnue. Utilise « Ouvrir les réglages ».",
      tone: "error",
    });
  });

  // Existing final punctuation is not doubled.
  it.each(["Erreur.", "Erreur !", "Erreur?", "Erreur…"])("keeps the punctuation of %j", (message) => {
    const feedback = describePermissionRequestOutcome("accessibility", { kind: "failed", message });
    expect(feedback.text).toBe(`Impossible de demander l'autorisation : ${message} Utilise « Ouvrir les réglages ».`);
  });

  // A blank failure message uses the generic sentence.
  it("uses the generic message for a blank failure", () => {
    const feedback = describePermissionRequestOutcome("screen_recording", { kind: "failed", message: "  " });
    expect(feedback.text).toBe(`Impossible de demander l'autorisation : ${GENERIC_ERROR_MESSAGE} Utilise « Ouvrir les réglages ».`);
  });
});

describe("describeOpenSettingsFailure", () => {
  // The manual path names the right pane.
  it.each(["accessibility", "screen_recording"] as const)("gives the path for %s", (kind) => {
    expect(describeOpenSettingsFailure(kind, "refusé")).toEqual({
      text: `Impossible d'ouvrir les réglages : refusé. Ouvre Réglages Système › Confidentialité et sécurité › ${PRIVACY_PANE_NAMES[kind]}.`,
      tone: "error",
    });
  });

  // A blank message uses the generic sentence.
  it("uses the generic message when blank", () => {
    expect(describeOpenSettingsFailure("accessibility", "").text).toBe(
      `Impossible d'ouvrir les réglages : ${GENERIC_ERROR_MESSAGE} Ouvre Réglages Système › Confidentialité et sécurité › Accessibilité.`,
    );
  });
});

describe("trayLocationLabel", () => {
  // Menu bar on macOS, notification area on Windows.
  it("names the tray location per OS", () => {
    expect(trayLocationLabel("macos")).toBe("la barre des menus");
    expect(trayLocationLabel("windows")).toBe("la zone de notification");
  });
});
