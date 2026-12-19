import { describe, expect, it } from "vitest";
import {
  STEP_TITLES,
  buildStepSequence,
  formatStepProgress,
  nextStepId,
  parseOnboardingStartStep,
  previousStepId,
  resolveStartStep,
  shouldResumeAtPermissions,
  stepProgress,
} from "./steps";
import type { OnboardingStartStep, StepId } from "./types";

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

describe("parseOnboardingStartStep", () => {
  // Only the exact "permissions" reply resumes.
  it("reads permissions", () => {
    expect(parseOnboardingStartStep("permissions")).toBe("permissions");
  });

  // "privacy" is the normal start.
  it("reads privacy", () => {
    expect(parseOnboardingStartStep("privacy")).toBe("privacy");
  });

  // Every other reply falls back to privacy.
  it.each([
    "Permissions",
    " permissions",
    "permissions ",
    "apiKey",
    "done",
    "",
    "unknown",
    null,
    undefined,
    0,
    1,
    NaN,
    true,
    {},
    { step: "permissions" },
    ["permissions"],
  ])("falls back to privacy for %j", (reply) => {
    expect(parseOnboardingStartStep(reply)).toBe("privacy");
  });
});

describe("resolveStartStep", () => {
  // macOS honours both requests.
  it.each<OnboardingStartStep>(["privacy", "permissions"])("on macOS, starts at %s when requested", (requested) => {
    expect(resolveStartStep(MACOS_SEQUENCE, requested)).toBe(requested);
  });

  // Windows has no permissions step: it starts at the beginning.
  it("on Windows, falls back to the first step for permissions", () => {
    expect(resolveStartStep(WINDOWS_SEQUENCE, "permissions")).toBe("privacy");
    expect(resolveStartStep(WINDOWS_SEQUENCE, "privacy")).toBe("privacy");
  });

  // The fallback is the sequence's first step, whatever it is.
  it("falls back to the sequence's own first step", () => {
    expect(resolveStartStep(["apiKey", "done"], "permissions")).toBe("apiKey");
  });

  // Works on the sequences buildStepSequence actually produces.
  it("agrees with buildStepSequence", () => {
    expect(resolveStartStep(buildStepSequence("macos"), "permissions")).toBe("permissions");
    expect(resolveStartStep(buildStepSequence("windows"), "permissions")).toBe("privacy");
  });
});

describe("shouldResumeAtPermissions", () => {
  // Rust asks, macOS has the step, not resumed yet, user elsewhere: jump.
  it.each<StepId | null>([null, "privacy", "apiKey", "done"])("resumes on macOS from %s", (currentStep) => {
    expect(shouldResumeAtPermissions(MACOS_SEQUENCE, "permissions", false, currentStep)).toBe(true);
  });

  // Already on the permissions step: nothing to do.
  it("does not resume when permissions is already shown", () => {
    expect(shouldResumeAtPermissions(MACOS_SEQUENCE, "permissions", false, "permissions")).toBe(false);
  });

  // Rust did not ask for it.
  it.each<StepId | null>([null, "privacy", "apiKey", "done"])("does not resume for a privacy request from %s", (currentStep) => {
    expect(shouldResumeAtPermissions(MACOS_SEQUENCE, "privacy", false, currentStep)).toBe(false);
  });

  // Windows has no permissions step.
  it.each<StepId | null>([null, "privacy", "apiKey", "done"])("never resumes on Windows from %s", (currentStep) => {
    expect(shouldResumeAtPermissions(WINDOWS_SEQUENCE, "permissions", false, currentStep)).toBe(false);
  });

  // Already resumed this session: never again, whatever the step.
  it.each<StepId | null>([null, "privacy", "apiKey", "permissions", "done"])(
    "does not resume twice, from %s",
    (currentStep) => {
      expect(shouldResumeAtPermissions(MACOS_SEQUENCE, "permissions", true, currentStep)).toBe(false);
    },
  );
});

/** Minimal model of the onboarding session as driven by main.ts. */
interface ResumeSession {
  currentStep: StepId | null;
  resumed: boolean;
}

/** One focus/visibility re-check: jumps to permissions when allowed and marks the session resumed. */
function applyResumeCheck(session: ResumeSession, sequence: readonly StepId[], requested: OnboardingStartStep): ResumeSession {
  // Mirrors resumeAtPermissionsIfRequested: the flag is set only when the jump happens.
  if (!shouldResumeAtPermissions(sequence, requested, session.resumed, session.currentStep)) {
    return session;
  }
  return { currentStep: "permissions", resumed: true };
}

/** Session state right after startup, as computed by startOnboarding. */
function startSession(sequence: readonly StepId[], requested: OnboardingStartStep): ResumeSession {
  // Opening straight at permissions counts as the one resume.
  const startStep = resolveStartStep(sequence, requested);
  return { currentStep: startStep, resumed: startStep === "permissions" };
}

describe("resume at most once per session", () => {
  // Opening at permissions uses up the resume: navigating away and refocusing does not jump back.
  it("does not jump back after starting at permissions", () => {
    const started = startSession(MACOS_SEQUENCE, "permissions");
    const navigatedAway: ResumeSession = { ...started, currentStep: "done" };
    expect(started).toEqual({ currentStep: "permissions", resumed: true });
    expect(applyResumeCheck(navigatedAway, MACOS_SEQUENCE, "permissions")).toEqual(navigatedAway);
  });

  // A late request jumps once; later re-checks leave the user where they navigated.
  it("jumps once on a late request, then lets the user navigate", () => {
    const started = startSession(MACOS_SEQUENCE, "privacy");
    const jumped = applyResumeCheck(started, MACOS_SEQUENCE, "permissions");
    const navigatedBack: ResumeSession = { ...jumped, currentStep: "apiKey" };
    expect(started).toEqual({ currentStep: "privacy", resumed: false });
    expect(jumped).toEqual({ currentStep: "permissions", resumed: true });
    expect(applyResumeCheck(navigatedBack, MACOS_SEQUENCE, "permissions")).toEqual(navigatedBack);
  });

  // Repeated "privacy" replies never consume the resume, so a later request still works.
  it("keeps the resume available while Rust answers privacy", () => {
    const started = startSession(MACOS_SEQUENCE, "privacy");
    const afterPrivacyChecks = [1, 2, 3].reduce((session) => applyResumeCheck(session, MACOS_SEQUENCE, "privacy"), started);
    expect(afterPrivacyChecks).toEqual(started);
    expect(applyResumeCheck(afterPrivacyChecks, MACOS_SEQUENCE, "permissions").currentStep).toBe("permissions");
  });

  // On Windows a permissions request never moves the user nor consumes anything.
  it("never jumps on Windows", () => {
    const started = startSession(WINDOWS_SEQUENCE, "permissions");
    expect(started).toEqual({ currentStep: "privacy", resumed: false });
    expect(applyResumeCheck({ ...started, currentStep: "apiKey" }, WINDOWS_SEQUENCE, "permissions")).toEqual({
      currentStep: "apiKey",
      resumed: false,
    });
  });
});

describe("STEP_TITLES", () => {
  // Every step has a non-empty title.
  it.each(MACOS_SEQUENCE)("has a title for %s", (step) => {
    expect(STEP_TITLES[step].trim().length).toBeGreaterThan(0);
  });
});
