// Pure step flow of the onboarding: which screens exist and how to move between them.

import type { OnboardingStartStep, Platform, StepId } from "./types";

/** French title shown above each step. */
export const STEP_TITLES: Readonly<Record<StepId, string>> = {
  privacy: "Ce que cursordef envoie",
  apiKey: "Clé API",
  permissions: "Autorisations macOS",
  done: "C'est prêt",
};

/** Position of a step, 1-based, within its sequence. */
export interface StepProgress {
  position: number;
  total: number;
}

/** Ordered steps for a platform; Windows needs no permission step. */
export function buildStepSequence(platform: Platform): StepId[] {
  // Only macOS gates text capture behind Accessibility / Screen Recording.
  if (platform === "macos") {
    return ["privacy", "apiKey", "permissions", "done"];
  }
  return ["privacy", "apiKey", "done"];
}

/** Step after `current`, or `null` at the end or when `current` is not in the sequence. */
export function nextStepId(sequence: readonly StepId[], current: StepId): StepId | null {
  const index = sequence.indexOf(current);
  if (index === -1 || index === sequence.length - 1) {
    return null;
  }
  return sequence[index + 1];
}

/** Step before `current`, or `null` at the start or when `current` is not in the sequence. */
export function previousStepId(sequence: readonly StepId[], current: StepId): StepId | null {
  const index = sequence.indexOf(current);
  if (index <= 0) {
    return null;
  }
  return sequence[index - 1];
}

/** 1-based position of `current`; `null` when it is not in the sequence. */
export function stepProgress(sequence: readonly StepId[], current: StepId): StepProgress | null {
  const index = sequence.indexOf(current);
  if (index === -1) {
    return null;
  }
  return { position: index + 1, total: sequence.length };
}

/** Reads the `get_onboarding_start_step` reply; anything unexpected means "privacy". */
export function parseOnboardingStartStep(reply: unknown): OnboardingStartStep {
  // Only an exact "permissions" resumes; a malformed reply falls back to the normal start.
  return reply === "permissions" ? "permissions" : "privacy";
}

/** First step to show: `requested` when the sequence has it, otherwise the sequence start. */
export function resolveStartStep(sequence: readonly StepId[], requested: OnboardingStartStep): StepId {
  // Windows has no "permissions" step: fall back to the first one.
  return sequence.includes(requested) ? requested : sequence[0];
}

/**
 * True when a reopened window must jump to the permissions step: Rust asks for it,
 * the sequence has it, it was not applied yet this session, and it is not already shown.
 */
export function shouldResumeAtPermissions(
  sequence: readonly StepId[],
  requested: OnboardingStartStep,
  alreadyResumed: boolean,
  currentStep: StepId | null,
): boolean {
  // One jump per session: after it, the user navigates freely.
  if (alreadyResumed || requested !== "permissions") {
    return false;
  }
  return sequence.includes("permissions") && currentStep !== "permissions";
}

/** "Étape 2 sur 4", or an empty string for an unknown step. */
export function formatStepProgress(progress: StepProgress | null): string {
  if (progress === null) {
    return "";
  }
  return `Étape ${progress.position} sur ${progress.total}`;
}
