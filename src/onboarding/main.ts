// Lane D — onboarding UI: privacy disclosure, macOS permissions, shortcut.

import { getFeatureFlags, getOnboardingStartStep, getPermissionStatus } from "./api";
import { element } from "./dom";
import { detectPlatformFromUserAgent, permissionRequirementsFor } from "./permissions";
import {
  buildStepSequence,
  formatStepProgress,
  nextStepId,
  previousStepId,
  resolveStartStep,
  shouldResumeAtPermissions,
  STEP_TITLES,
  stepProgress,
} from "./steps";
import type { OnboardingStartStep, Platform, StepId } from "./types";
import { renderDoneStep } from "./views/doneView";
import { renderPermissionsStep } from "./views/permissionsView";
import { renderPrivacyStep } from "./views/privacyView";
import type { StepContext, StepView } from "./views/stepView";

/** Mutable state of the onboarding window. */
interface OnboardingController {
  root: HTMLElement;
  platform: Platform;
  sequence: StepId[];
  current: StepView | null;
  currentStepId: StepId | null;
  /** True once the page has opened (or jumped to) "permissions" on Rust's request. */
  resumedAtPermissions: boolean;
  /** Whether the Screen Recording row should be shown on macOS (from feature flags). */
  showScreenRecording: boolean;
}

/** Asks Rust for the active feature flags; defaults to showing Screen Recording on failure. */
async function fetchShowScreenRecording(): Promise<boolean> {
  try {
    const flags = await getFeatureFlags();
    return flags.ocrFallbackEnabled && flags.onboarding.showScreenRecording;
  } catch {
    return true;
  }
}

/** Asks Rust where to start; a failed command means the normal start. */
async function fetchOnboardingStartStep(): Promise<OnboardingStartStep> {
  try {
    return await getOnboardingStartStep();
  } catch {
    return "privacy";
  }
}

/** Asks Rust for the platform; falls back to the user agent if the command fails. */
async function resolvePlatform(): Promise<Platform> {
  try {
    return (await getPermissionStatus()).platform;
  } catch {
    return detectPlatformFromUserAgent(navigator.userAgent);
  }
}

/** Builds the view for one step (Windows never reaches "permissions": see `buildStepSequence`). */
function renderStepView(controller: OnboardingController, stepId: StepId, context: StepContext): StepView {
  switch (stepId) {
    case "privacy":
      return renderPrivacyStep(context);
    case "permissions": {
      const base = permissionRequirementsFor(context.platform);
      return renderPermissionsStep(context, {
        screenRecordingRequired: base.screenRecordingRequired && controller.showScreenRecording,
      });
    }
    case "done":
      return renderDoneStep(context);
  }
}

/** Navigation callbacks for `stepId`; `goBack` is null on the first step. */
function createStepContext(controller: OnboardingController, stepId: StepId): StepContext {
  const next = nextStepId(controller.sequence, stepId);
  const previous = previousStepId(controller.sequence, stepId);
  return {
    platform: controller.platform,
    goNext: () => (next === null ? undefined : showStep(controller, next)),
    goBack: previous === null ? null : () => showStep(controller, previous),
  };
}

/** Header with "Étape n sur N" and the step title. */
function renderStepHeader(controller: OnboardingController, stepId: StepId): HTMLElement {
  const progress = formatStepProgress(stepProgress(controller.sequence, stepId));
  return element("header", { className: "header" }, [
    element("p", { className: "progress", text: progress }),
    element("h1", { text: STEP_TITLES[stepId] }),
  ]);
}

/** Disposes the current step and renders `stepId` in its place. */
function showStep(controller: OnboardingController, stepId: StepId): void {
  controller.current?.dispose?.();
  const view = renderStepView(controller, stepId, createStepContext(controller, stepId));
  controller.current = view;
  controller.currentStepId = stepId;
  controller.root.replaceChildren(renderStepHeader(controller, stepId), view.root);
  // Move keyboard focus to the new step for screen readers and keyboard users.
  view.root.querySelector<HTMLElement>("input, button")?.focus();
}

/**
 * Window reopened by Rust after a macOS restart: jump once to "permissions".
 * The startup decision may land after the page loaded, hence this re-check on focus.
 */
async function resumeAtPermissionsIfRequested(controller: OnboardingController): Promise<void> {
  // Already resumed this session: skip the round-trip.
  if (controller.resumedAtPermissions) {
    return;
  }
  const requested = await fetchOnboardingStartStep();
  // Re-check after the await: focus and visibility events can overlap.
  if (!shouldResumeAtPermissions(controller.sequence, requested, controller.resumedAtPermissions, controller.currentStepId)) {
    return;
  }
  controller.resumedAtPermissions = true;
  showStep(controller, "permissions");
}

/** Re-asks Rust for the start step whenever the window is focused or becomes visible. */
function watchForPermissionsResume(controller: OnboardingController): void {
  const recheck = () => void resumeAtPermissionsIfRequested(controller);
  window.addEventListener("focus", recheck);
  // Only a page that became visible needs a check, not one being hidden.
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") {
      recheck();
    }
  });
}

/** Builds the controller for this platform, before any step is shown. */
function createController(root: HTMLElement, platform: Platform, showScreenRecording: boolean): OnboardingController {
  const sequence = buildStepSequence(platform);
  return { root, platform, sequence, current: null, currentStepId: null, resumedAtPermissions: false, showScreenRecording };
}

/** Entry point: resolves the platform and start step, shows it, then watches for a resume. */
async function startOnboarding(): Promise<void> {
  const root = document.querySelector<HTMLElement>("#app");
  if (root === null) {
    return;
  }
  const [platform, requested, showScreenRecording] = await Promise.all([
    resolvePlatform(),
    fetchOnboardingStartStep(),
    fetchShowScreenRecording(),
  ]);
  const controller = createController(root, platform, showScreenRecording);
  const startStep = resolveStartStep(controller.sequence, requested);
  // Opening straight at "permissions" counts as the one resume of this session.
  controller.resumedAtPermissions = startStep === "permissions";
  showStep(controller, startStep);
  watchForPermissionsResume(controller);
}

void startOnboarding();
