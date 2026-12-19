// Contract shared by every onboarding step view.

import { button, element } from "../dom";
import type { Platform } from "../types";

/** What a step view can use from the controller. */
export interface StepContext {
  platform: Platform;
  /** Moves to the next step (no-op on the last one). */
  goNext: () => void;
  /** Moves back, or `null` on the first step. */
  goBack: (() => void) | null;
}

/** A rendered step; `dispose` removes listeners registered outside `root`. */
export interface StepView {
  root: HTMLElement;
  dispose?: () => void;
}

/** Footer row with an optional "Retour" button on the left and actions on the right. */
export function stepFooter(context: StepContext, actions: HTMLElement[]): HTMLElement {
  const backSlot = element("div", { className: "footer__back" });
  if (context.goBack !== null) {
    backSlot.append(button("Retour", context.goBack, "secondary"));
  }
  const actionSlot = element("div", { className: "footer__actions" }, actions);
  return element("footer", { className: "footer" }, [backSlot, actionSlot]);
}
