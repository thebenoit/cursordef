import { describe, expect, it } from "vitest";
import { GENERIC_ERROR_MESSAGE } from "./messages";
import {
  ACCESSIBILITY_MISSING_MESSAGE,
  ALL_PERMISSIONS_GRANTED_MESSAGE,
  SCREEN_RECORDING_MISSING_MESSAGE,
  canContinuePermissionStep,
  describeMissingPermissions,
  detectPlatformFromUserAgent,
  isPermissionStepNeeded,
  missingPermissions,
  parsePermissionStatus,
  permissionRequirementsFor,
  permissionStateLabel,
  settlePermissionRequest,
} from "./permissions";
import type { PermissionRequirements, PermissionStatus, PrivacySettingsKind } from "./types";

const WITH_SCREEN_RECORDING: PermissionRequirements = { screenRecordingRequired: true };
const WITHOUT_SCREEN_RECORDING: PermissionRequirements = { screenRecordingRequired: false };

/** A macOS status with the given grants. */
function macStatus(accessibility: boolean, screenRecording: boolean): PermissionStatus {
  return { platform: "macos", accessibility, screenRecording };
}

describe("permissionRequirementsFor", () => {
  // Screen Recording is required on macOS only.
  it("requires Screen Recording on macOS only", () => {
    expect(permissionRequirementsFor("macos")).toEqual(WITH_SCREEN_RECORDING);
    expect(permissionRequirementsFor("windows")).toEqual(WITHOUT_SCREEN_RECORDING);
  });

  // The permission step exists on macOS only.
  it("needs the permission step on macOS only", () => {
    expect(isPermissionStepNeeded("macos")).toBe(true);
    expect(isPermissionStepNeeded("windows")).toBe(false);
  });
});

describe("missingPermissions", () => {
  // With Screen Recording required: accessibility first, then screen recording.
  it.each<[boolean, boolean, PrivacySettingsKind[]]>([
    [false, false, ["accessibility", "screen_recording"]],
    [false, true, ["accessibility"]],
    [true, false, ["screen_recording"]],
    [true, true, []],
  ])("with screen recording required, a11y=%s sr=%s → %j", (accessibility, screenRecording, expected) => {
    expect(missingPermissions(macStatus(accessibility, screenRecording), WITH_SCREEN_RECORDING)).toEqual(expected);
  });

  // Without Screen Recording required, only accessibility counts.
  it.each<[boolean, boolean, PrivacySettingsKind[]]>([
    [false, false, ["accessibility"]],
    [false, true, ["accessibility"]],
    [true, false, []],
    [true, true, []],
  ])("without screen recording required, a11y=%s sr=%s → %j", (accessibility, screenRecording, expected) => {
    expect(missingPermissions(macStatus(accessibility, screenRecording), WITHOUT_SCREEN_RECORDING)).toEqual(expected);
  });

});

describe("canContinuePermissionStep", () => {
  // Accessibility alone is enough, whatever Screen Recording says.
  it.each<[boolean, boolean]>([
    [true, true],
    [true, false],
  ])("allows continuing with accessibility granted (screen recording=%s)", (accessibility, screenRecording) => {
    expect(canContinuePermissionStep(macStatus(accessibility, screenRecording))).toBe(true);
  });

  // Without Accessibility the shortcut cannot work, so the user stays on the step.
  it.each<[boolean, boolean]>([
    [false, false],
    [false, true],
  ])("blocks continuing without accessibility (screen recording=%s)", (accessibility, screenRecording) => {
    expect(canContinuePermissionStep(macStatus(accessibility, screenRecording))).toBe(false);
  });
});

describe("describeMissingPermissions", () => {
  // Nothing missing: everything is granted.
  it("reports all granted", () => {
    expect(describeMissingPermissions([])).toBe(ALL_PERMISSIONS_GRANTED_MESSAGE);
    expect(ALL_PERMISSIONS_GRANTED_MESSAGE).toBe("Tout est autorisé.");
  });

  // Accessibility wins whatever the order.
  it.each([[["accessibility"]], [["accessibility", "screen_recording"]], [["screen_recording", "accessibility"]]] as const)(
    "reports accessibility first for %j",
    (missing) => {
      expect(describeMissingPermissions(missing)).toBe(ACCESSIBILITY_MISSING_MESSAGE);
    },
  );

  // Only Screen Recording missing.
  it("reports screen recording alone", () => {
    expect(describeMissingPermissions(["screen_recording"])).toBe(SCREEN_RECORDING_MISSING_MESSAGE);
  });
});

describe("settlePermissionRequest", () => {
  // Only a literal true is granted.
  it("returns granted for true", async () => {
    await expect(settlePermissionRequest(async () => true)).resolves.toEqual({ kind: "granted" });
  });

  // false is denied.
  it("returns denied for false", async () => {
    await expect(settlePermissionRequest(async () => false)).resolves.toEqual({ kind: "denied" });
  });

  // Truthy non-boolean values from a loose backend are denied.
  it("returns denied for a truthy non-boolean", async () => {
    const looseRequest = (async () => "true") as unknown as () => Promise<boolean>;
    await expect(settlePermissionRequest(looseRequest)).resolves.toEqual({ kind: "denied" });
  });

  // A rejected string keeps its message.
  it("returns failed with the rejection string", async () => {
    await expect(settlePermissionRequest(() => Promise.reject("Commande inconnue"))).resolves.toEqual({
      kind: "failed",
      message: "Commande inconnue",
    });
  });

  // A rejected Error keeps its message.
  it("returns failed with the Error message", async () => {
    await expect(settlePermissionRequest(() => Promise.reject(new Error("boom")))).resolves.toEqual({
      kind: "failed",
      message: "boom",
    });
  });

  // A synchronous throw is also caught.
  it("catches a synchronous throw", async () => {
    const throwing = (): Promise<boolean> => {
      throw new Error("sync");
    };
    await expect(settlePermissionRequest(throwing)).resolves.toEqual({ kind: "failed", message: "sync" });
  });

  // A rejection without a usable message falls back to the generic one.
  it("falls back to the generic message", async () => {
    await expect(settlePermissionRequest(() => Promise.reject(undefined))).resolves.toEqual({
      kind: "failed",
      message: GENERIC_ERROR_MESSAGE,
    });
  });
});

describe("parsePermissionStatus", () => {
  // A valid payload is returned field by field, extra fields dropped.
  it("accepts a valid payload", () => {
    expect(parsePermissionStatus({ platform: "windows", accessibility: true, screenRecording: false, extra: 1 })).toEqual({
      platform: "windows",
      accessibility: true,
      screenRecording: false,
    });
  });

  // Malformed payloads are rejected.
  it.each([
    null,
    undefined,
    "macos",
    42,
    {},
    { platform: "linux", accessibility: true, screenRecording: true },
    { platform: "macOS", accessibility: true, screenRecording: true },
    { platform: "macos", accessibility: "true", screenRecording: true },
    { platform: "macos", accessibility: true, screenRecording: 1 },
    { platform: "macos", accessibility: true },
    { platform: "macos", accessibility: true, screen_recording: true },
    { accessibility: true, screenRecording: true },
  ])("rejects %j", (raw) => {
    expect(parsePermissionStatus(raw)).toBeNull();
  });

  // An array is rejected (it has none of the fields).
  it("rejects an array", () => {
    expect(parsePermissionStatus([])).toBeNull();
  });
});

describe("permissionStateLabel", () => {
  // French badge text.
  it("labels both states", () => {
    expect(permissionStateLabel(true)).toBe("Autorisée");
    expect(permissionStateLabel(false)).toBe("Non autorisée");
  });
});

describe("detectPlatformFromUserAgent", () => {
  // Mac user agents map to macOS; anything else to Windows.
  it.each([
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15", "macos"],
    ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Edg/120", "windows"],
    ["", "windows"],
  ])("maps %j to %s", (userAgent, expected) => {
    expect(detectPlatformFromUserAgent(userAgent)).toBe(expected);
  });
});
