// Step 3 (macOS only): Accessibility and, when OCR is enabled, Screen Recording.

import { getPermissionStatus, openPrivacySettings, requestAccessibilityPermission } from "../api";
import { button, element, feedbackArea, runWhileBusy, showFeedback } from "../dom";
import { describeInvokeError } from "../messages";
import { arePermissionsSatisfied, permissionStateLabel } from "../permissions";
import type { PermissionRequirements, PermissionStatus, PrivacySettingsKind } from "../types";
import { stepFooter, type StepContext, type StepView } from "./stepView";

/** Static description of one permission row. */
interface PermissionRowSpec {
  kind: PrivacySettingsKind;
  title: string;
  description: string;
  /** Reads this permission's flag from the status payload. */
  isGranted: (status: PermissionStatus) => boolean;
}

/** Accessibility: reads the selected word and its sentence. */
const ACCESSIBILITY_ROW: PermissionRowSpec = {
  kind: "accessibility",
  title: "Accessibilité",
  description: "Permet de lire le mot sélectionné et la phrase autour, et de simuler la copie quand l'app ne l'expose pas.",
  isGranted: (status) => status.accessibility,
};

/** Screen Recording: needed only for the OCR fallback. */
const SCREEN_RECORDING_ROW: PermissionRowSpec = {
  kind: "screen_recording",
  title: "Enregistrement de l'écran",
  description: "Permet de lire la phrase autour du mot par reconnaissance de texte quand l'app ne la donne pas. Seule la phrase est envoyée, jamais l'image.",
  isGranted: (status) => status.screenRecording,
};

/** A rendered row and its status badge. */
interface PermissionRow {
  spec: PermissionRowSpec;
  root: HTMLElement;
  badge: HTMLSpanElement;
}

/** Elements the step updates after each status check. */
interface PermissionElements {
  rows: PermissionRow[];
  continueButton: HTMLButtonElement;
  recheckButton: HTMLButtonElement;
  feedback: HTMLParagraphElement;
}

/** Renders the rows, checks status now and again whenever the window regains focus. */
export function renderPermissionsStep(context: StepContext, requirements: PermissionRequirements): StepView {
  // `refresh` is only called after `elements` exists (on click, focus or the call below).
  const refresh = () => void refreshPermissionStatus(elements, requirements);
  const elements = createPermissionElements(context, requirements, refresh);
  bindRowActions(elements.rows, refresh);
  // Returning from System Settings focuses the window again: re-check automatically.
  window.addEventListener("focus", refresh);
  refresh();
  const root = buildPermissionsLayout(context, elements);
  return { root, dispose: () => window.removeEventListener("focus", refresh) };
}

/** Builds rows, buttons and feedback for the required permissions. */
function createPermissionElements(
  context: StepContext,
  requirements: PermissionRequirements,
  onRecheck: () => void,
): PermissionElements {
  const specs = requirements.screenRecordingRequired ? [ACCESSIBILITY_ROW, SCREEN_RECORDING_ROW] : [ACCESSIBILITY_ROW];
  const continueButton = button("Continuer", context.goNext);
  continueButton.disabled = true;
  const feedback = feedbackArea();
  feedback.hidden = true;
  const recheckButton = button("Vérifier à nouveau", onRecheck, "secondary");
  return { rows: specs.map(createPermissionRow), continueButton, recheckButton, feedback };
}

/** Lays out intro, rows, recheck, feedback and footer ("Plus tard" lets the user skip). */
function buildPermissionsLayout(context: StepContext, elements: PermissionElements): HTMLElement {
  const intro = element("p", { text: "macOS demande ton accord pour que cursordef lise la sélection dans tes autres apps." });
  const later = button("Plus tard", context.goNext, "link");
  const footer = stepFooter(context, [later, elements.continueButton]);
  const recheckRow = element("div", { className: "recheck" }, [elements.recheckButton]);
  return element("section", { className: "step" }, [intro, ...elements.rows.map((row) => row.root), recheckRow, elements.feedback, footer]);
}

/** Creates one row with title, description, badge and an action slot. */
function createPermissionRow(spec: PermissionRowSpec): PermissionRow {
  const badge = element("span", { className: "badge", text: "Vérification…" });
  const heading = element("div", { className: "permission__heading" }, [element("strong", { text: spec.title }), badge]);
  const description = element("p", { className: "permission__description", text: spec.description });
  const actions = element("div", { className: "permission__actions" });
  const root = element("div", { className: "permission" }, [heading, description, actions]);
  return { spec, root, badge };
}

/** Adds "Autoriser" (Accessibility only) and "Ouvrir les réglages" to each row. */
function bindRowActions(rows: PermissionRow[], refresh: () => void): void {
  for (const row of rows) {
    const actions = row.root.querySelector(".permission__actions");
    if (actions === null) {
      continue;
    }
    if (row.spec.kind === "accessibility") {
      actions.append(createRequestAccessibilityButton(refresh));
    }
    actions.append(createOpenSettingsButton(row.spec.kind));
  }
}

/** Shows the system Accessibility prompt, then re-checks. */
function createRequestAccessibilityButton(refresh: () => void): HTMLButtonElement {
  const requestButton = button("Autoriser", () => {
    void runWhileBusy(requestButton, "Demande…", requestAccessibilityPermission).catch(() => undefined).finally(refresh);
  });
  return requestButton;
}

/** Opens the matching System Settings pane. */
function createOpenSettingsButton(kind: PrivacySettingsKind): HTMLButtonElement {
  return button("Ouvrir les réglages", () => void openPrivacySettings(kind).catch(() => undefined), "secondary");
}

/** Fetches the status and updates badges, "Continuer" and feedback. */
async function refreshPermissionStatus(elements: PermissionElements, requirements: PermissionRequirements): Promise<void> {
  try {
    const status = await getPermissionStatus();
    elements.rows.forEach((row) => updateRowBadge(row, status));
    const satisfied = arePermissionsSatisfied(status, requirements);
    elements.continueButton.disabled = !satisfied;
    showPermissionSummary(elements.feedback, satisfied);
  } catch (error) {
    showFeedback(elements.feedback, describeInvokeError(error), "error");
  }
}

/** Sets a row's badge text and tone from the latest status. */
function updateRowBadge(row: PermissionRow, status: PermissionStatus): void {
  const granted = row.spec.isGranted(status);
  row.badge.textContent = permissionStateLabel(granted);
  row.badge.dataset.granted = String(granted);
}

/** Explains what happens when a permission is still missing. */
function showPermissionSummary(feedback: HTMLParagraphElement, satisfied: boolean): void {
  if (satisfied) {
    showFeedback(feedback, "Tout est autorisé.", "success");
    return;
  }
  showFeedback(feedback, "Sans ces autorisations, le raccourci ne pourra pas lire ta sélection. Après les avoir accordées, reviens ici : l'état se met à jour.", "info");
}
