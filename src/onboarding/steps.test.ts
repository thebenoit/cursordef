import { describe, expect, it } from "vitest";
import {
  STEP_TITLES,
  buildStepSequence,
  formatStepProgress,
  nextStepId,
  previousStepId,
  stepProgress,
} from "./steps";
import type { StepId } from "./types";

const MACOS_SEQUENCE: StepId[] = ["privacy", "apiKey", "permissions", "done"];
const WINDOWS_SEQUENCE: StepId[] = ["privacy", "apiKey", "done"];

describe("buildStepSequence", () => {
  // macOS includes the permission step.
  it("includes permissions on macOS", () => {
    expect(buildStepSequence("macos")).toEqual(MACOS_SEQUENCE);
  });

  // Windows skips it.
  it("skips permissions on Windows", () => {
    expect(buildStepSequence("windows")).toEqual(WINDOWS_SEQUENCE);
  });

  // Each call returns a fresh array.
  it("returns a new array each time", () => {
    expect(buildStepSequence("macos")).not.toBe(buildStepSequence("macos"));
  });
});

describe("nextStepId", () => {
  // Walks forward through the macOS sequence.
  it.each<[StepId, StepId | null]>([
    ["privacy", "apiKey"],
    ["apiKey", "permissions"],
    ["permissions", "done"],
    ["done", null],
  ])("on macOS, after %s comes %s", (current, expected) => {
    expect(nextStepId(MACOS_SEQUENCE, current)).toBe(expected);
  });

  // Windows goes straight from the key to done.
  it("on Windows, goes from apiKey to done", () => {
    expect(nextStepId(WINDOWS_SEQUENCE, "apiKey")).toBe("done");
    expect(nextStepId(WINDOWS_SEQUENCE, "done")).toBeNull();
  });

  // A step missing from the sequence has no next step.
  it("returns null for a step not in the sequence", () => {
    expect(nextStepId(WINDOWS_SEQUENCE, "permissions")).toBeNull();
  });

  // An empty sequence has no next step.
  it("returns null for an empty sequence", () => {
    expect(nextStepId([], "privacy")).toBeNull();
  });
});

describe("previousStepId", () => {
  // Walks backward through the macOS sequence.
  it.each<[StepId, StepId | null]>([
    ["privacy", null],
    ["apiKey", "privacy"],
    ["permissions", "apiKey"],
    ["done", "permissions"],
  ])("on macOS, before %s comes %s", (current, expected) => {
    expect(previousStepId(MACOS_SEQUENCE, current)).toBe(expected);
  });

  // Windows goes back from done to the key.
  it("on Windows, goes back from done to apiKey", () => {
    expect(previousStepId(WINDOWS_SEQUENCE, "done")).toBe("apiKey");
  });

  // A step missing from the sequence has no previous step.
  it("returns null for a step not in the sequence", () => {
    expect(previousStepId(WINDOWS_SEQUENCE, "permissions")).toBeNull();
    expect(previousStepId([], "done")).toBeNull();
  });
});

describe("stepProgress and formatStepProgress", () => {
  // Positions are 1-based.
  it("reports 1-based positions", () => {
    expect(stepProgress(MACOS_SEQUENCE, "privacy")).toEqual({ position: 1, total: 4 });
    expect(stepProgress(MACOS_SEQUENCE, "done")).toEqual({ position: 4, total: 4 });
    expect(stepProgress(WINDOWS_SEQUENCE, "done")).toEqual({ position: 3, total: 3 });
  });

  // An unknown step has no progress.
  it("returns null for a step not in the sequence", () => {
    expect(stepProgress(WINDOWS_SEQUENCE, "permissions")).toBeNull();
  });

  // The French label, or nothing for an unknown step.
  it("formats the progress in French", () => {
    expect(formatStepProgress({ position: 2, total: 4 })).toBe("Étape 2 sur 4");
    expect(formatStepProgress(null)).toBe("");
  });
});

describe("STEP_TITLES", () => {
  // Every step has a non-empty title.
  it.each(MACOS_SEQUENCE)("has a title for %s", (step) => {
    expect(STEP_TITLES[step].trim().length).toBeGreaterThan(0);
  });
});
