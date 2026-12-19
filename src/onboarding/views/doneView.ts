// Step 4: shows the global shortcut and how to use cursordef.

import { getShortcutLabel, hideOnboardingWindow } from "../api";
import { button, element, feedbackArea, showFeedback } from "../dom";
import { displayableShortcutLabel, SHORTCUT_FALLBACK_LABEL, splitShortcutLabel, trayLocationLabel } from "../messages";
import { stepFooter, type StepContext, type StepView } from "./stepView";

/** Renders usage instructions; the shortcut is filled in once Rust answers. */
export function renderDoneStep(context: StepContext): StepView {
  const shortcutSlot = element("span", { className: "shortcut", text: SHORTCUT_FALLBACK_LABEL });
  const feedback = feedbackArea();
  feedback.hidden = true;
  void fillShortcut(shortcutSlot);
  const howTo = buildUsageInstructions(shortcutSlot, context);
  const finish = button("Terminer", () => void closeOnboarding(feedback));
  const footer = stepFooter(context, [finish]);
  return { root: element("section", { className: "step" }, [howTo, feedback, footer]) };
}

/** Ordered list: select, press, read; plus where the tray menu lives. */
function buildUsageInstructions(shortcutSlot: HTMLElement, context: StepContext): HTMLElement {
  const press = element("li", {}, [document.createTextNode("Appuie sur "), shortcutSlot, document.createTextNode(".")]);
  const steps = element("ol", { className: "points" }, [
    element("li", { text: "Surligne un mot ou une expression dans n'importe quelle app." }),
    press,
    element("li", { text: "La définition apparaît dans une bulle près de ta sélection. Échap ou un clic ailleurs la ferme." }),
  ]);
  const tray = element("p", {
    className: "hint",
    text: `Pour mettre en pause, exporter ou effacer le journal, utilise l'icône cursordef dans ${trayLocationLabel(context.platform)}.`,
  });
  return element("div", {}, [steps, tray]);
}

/** Replaces the placeholder with one <kbd> per key; keeps the fallback on failure. */
async function fillShortcut(slot: HTMLElement): Promise<void> {
  try {
    const label = displayableShortcutLabel(await getShortcutLabel());
    const keys = splitShortcutLabel(label);
    if (label === SHORTCUT_FALLBACK_LABEL || keys.length === 0) {
      return;
    }
    slot.replaceChildren(...keys.map((key) => element("kbd", { text: key })));
  } catch {
    // The fallback text already tells the user to use the configured shortcut.
  }
}

/** Hides the window; if the capability is missing, tells the user to close it. */
async function closeOnboarding(feedback: HTMLParagraphElement): Promise<void> {
  try {
    await hideOnboardingWindow();
  } catch {
    showFeedback(feedback, "Tu peux fermer cette fenêtre : cursordef reste actif.", "info");
  }
}
