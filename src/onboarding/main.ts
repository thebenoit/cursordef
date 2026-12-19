// Lane D — onboarding UI: privacy disclosure, API key entry, macOS permissions, shortcut.

import { getPermissionStatus } from "./api";
import { element } from "./dom";
import { detectPlatformFromUserAgent, permissionRequirementsFor } from "./permissions";
import { buildStepSequence, formatStepProgress, nextStepId, previousStepId, STEP_TITLES, stepProgress } from "./steps";
import type { Platform, StepId } from "./types";
import { renderApiKeyStep } from "./views/apiKeyView";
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
function renderStepView(stepId: StepId, context: StepContext): StepView {
  switch (stepId) {
    case "privacy":
      return renderPrivacyStep(context);
    case "apiKey":
      return renderApiKeyStep(context);
    case "permissions":
      return renderPermissionsStep(context, permissionRequirementsFor(context.platform));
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
  const view = renderStepView(stepId, createStepContext(controller, stepId));
  controller.current = view;
  controller.root.replaceChildren(renderStepHeader(controller, stepId), view.root);
  // Move keyboard focus to the new step for screen readers and keyboard users.
  view.root.querySelector<HTMLElement>("input, button")?.focus();
}

/** Entry point: resolves the platform, then shows the first step. */
async function startOnboarding(): Promise<void> {
  const root = document.querySelector<HTMLElement>("#app");
  if (root === null) {
    return;
  }
  const platform = await resolvePlatform();
  const controller: OnboardingController = { root, platform, sequence: buildStepSequence(platform), current: null };
  showStep(controller, controller.sequence[0]);
}

void startOnboarding();
