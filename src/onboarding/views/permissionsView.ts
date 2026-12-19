// Step 3 (macOS only): Accessibility and, since Vision OCR runs (decision 7A), Screen Recording.

import {
  forgetScreenRecordingRequest,
  getPermissionStatus,
  openPrivacySettings,
  requestAccessibilityPermission,
  requestScreenRecordingPermission,
} from "../api";
import { button, element, feedbackArea, runWhileBusy, showFeedback } from "../dom";
import {
  describeInvokeError,
  describeOpenSettingsFailure,
  describePermissionRequestOutcome,
  PRIVACY_PANE_NAMES,
  type PermissionFeedback,
} from "../messages";
import {
  canContinuePermissionStep,
  describeMissingPermissions,
  missingPermissions,
  permissionStateLabel,
  settlePermissionRequest,
} from "../permissions";
import type { PermissionRequirements, PermissionStatus, PrivacySettingsKind } from "../types";
import { stepFooter, type StepContext, type StepView } from "./stepView";

/** Static description of one permission row. */
interface PermissionRowSpec {
  kind: PrivacySettingsKind;
  title: string;
  description: string;
  /** Extra hint under the description (e.g. the restart warning), if any. */
  note?: string;
  /** Reads this permission's flag from the status payload. */
  isGranted: (status: PermissionStatus) => boolean;
  /** Shows the system prompt; resolves to whether it is granted now. */
  request: () => Promise<boolean>;
}

/** Accessibility: reads the selected word and its sentence. */
const ACCESSIBILITY_ROW: PermissionRowSpec = {
  kind: "accessibility",
  title: PRIVACY_PANE_NAMES.accessibility,
  description: "Permet de lire le mot sélectionné et la phrase autour, et de simuler la copie quand l'app ne l'expose pas.",
  note: "Si cursordef est déjà coché dans les Réglages mais n'est pas détecté (souvent après une mise à jour), sélectionne-le, retire-le avec « − », puis rajoute-le.",
  isGranted: (status) => status.accessibility,
  request: requestAccessibilityPermission,
};

/** Screen Recording: lets the OCR fallback read the text around the selection. */
const SCREEN_RECORDING_ROW: PermissionRowSpec = {
  kind: "screen_recording",
  title: PRIVACY_PANE_NAMES.screen_recording,
  description:
    "Sert uniquement à lire le texte autour de ta sélection quand l'app ne le fournit pas, par reconnaissance du texte affiché près du mot. Rien n'est enregistré : l'image n'est ni sauvegardée ni envoyée, seul le contexte retenu (environ 500 caractères au maximum) part avec la demande de définition.",
  note: "Après l'avoir accordée, macOS peut te demander de quitter et rouvrir cursordef. Tu peux aussi passer cette étape : le mot sera alors parfois défini sans la phrase autour.",
  isGranted: (status) => status.screenRecording,
  request: requestScreenRecordingPermission,
};

/** A rendered row, its status badge and its own feedback line. */
interface PermissionRow {
  spec: PermissionRowSpec;
  root: HTMLElement;
  badge: HTMLSpanElement;
  actions: HTMLDivElement;
  feedback: HTMLParagraphElement;
}

/** Elements the step updates after each status check. */
interface PermissionElements {
  rows: PermissionRow[];
  continueButton: HTMLButtonElement;
  recheckButton: HTMLButtonElement;
  feedback: HTMLParagraphElement;
}

/** Polling interval while the permissions step is open (picks up toggles in System Settings live). */
const PERMISSION_POLL_MS = 1000;

/** Renders the rows, checks status now, polls every second, and re-checks on focus. */
export function renderPermissionsStep(context: StepContext, requirements: PermissionRequirements): StepView {
  // `refresh` is only called after `elements` exists (on click, focus, poll or the call below).
  const refresh = createLatestOnlyRefresh((isLatest) => refreshPermissionStatus(elements, requirements, isLatest));
  const elements = createPermissionElements(context, requirements, refresh);
  bindRowActions(elements.rows, refresh);
  // Returning from System Settings focuses the window again: re-check automatically.
  window.addEventListener("focus", refresh);
  const pollTimer = window.setInterval(refresh, PERMISSION_POLL_MS);
  refresh();
  const root = buildPermissionsLayout(context, elements);
  return {
    root,
    dispose: () => {
      window.removeEventListener("focus", refresh);
      window.clearInterval(pollTimer);
    },
  };
}

/** Wraps a status check so only the most recent call may update the UI (focus + click can overlap). */
function createLatestOnlyRefresh(check: (isLatest: () => boolean) => Promise<void>): () => void {
  let latestCallId = 0;
  return () => {
    // Each call gets an id; an older reply arriving late sees it is no longer the latest.
    const callId = ++latestCallId;
    void check(() => callId === latestCallId);
  };
}

/** Rows shown for these requirements, Accessibility first. */
function permissionRowSpecsFor(requirements: PermissionRequirements): PermissionRowSpec[] {
  return requirements.screenRecordingRequired ? [ACCESSIBILITY_ROW, SCREEN_RECORDING_ROW] : [ACCESSIBILITY_ROW];
}

/** Builds rows, buttons and feedback for the required permissions. */
function createPermissionElements(
  context: StepContext,
  requirements: PermissionRequirements,
  onRecheck: () => void,
): PermissionElements {
  // "Continuer" stays disabled until a status check says everything is granted.
  const continueButton = button("Continuer", context.goNext);
  continueButton.disabled = true;
  const feedback = hiddenFeedbackArea();
  const recheckButton = button("Vérifier à nouveau", onRecheck, "secondary");
  const rows = permissionRowSpecsFor(requirements).map(createPermissionRow);
  return { rows, continueButton, recheckButton, feedback };
}

/** Lays out intro, rows, recheck, feedback and footer ("Plus tard" lets the user skip). */
function buildPermissionsLayout(context: StepContext, elements: PermissionElements): HTMLElement {
  const intro = element("p", {
    text: "macOS demande ton accord pour que cursordef lise ta sélection dans tes autres apps. Tu peux aussi le faire plus tard depuis les Réglages Système.",
  });
  const later = button("Plus tard", () => postponePermissions(context), "link");
  const footer = stepFooter(context, [later, elements.continueButton]);
  const recheckRow = element("div", { className: "recheck" }, [elements.recheckButton]);
  return element("section", { className: "step" }, [intro, ...elements.rows.map((row) => row.root), recheckRow, elements.feedback, footer]);
}

/**
 * "Plus tard": the user chose to postpone, so onboarding stops reopening here after restarts.
 * They can still come back via the tray ("Configurer…").
 */
function postponePermissions(context: StepContext): void {
  // Best effort: a failure only means onboarding reopens here once more at next launch.
  void forgetScreenRecordingRequest().catch(() => undefined);
  context.goNext();
}

/** Creates one row with title, badge, description, optional note, actions and feedback. */
function createPermissionRow(spec: PermissionRowSpec): PermissionRow {
  const badge = element("span", { className: "badge", text: "Vérification…" });
  const heading = element("div", { className: "permission__heading" }, [element("strong", { text: spec.title }), badge]);
  const actions = element("div", { className: "permission__actions" });
  const feedback = hiddenFeedbackArea();
  const children = [heading, ...createRowTexts(spec), actions, feedback];
  const root = element("div", { className: "permission" }, children);
  return { spec, root, badge, actions, feedback };
}

/** Description paragraph, plus the note paragraph when the spec has one. */
function createRowTexts(spec: PermissionRowSpec): HTMLParagraphElement[] {
  const description = element("p", { className: "permission__description", text: spec.description });
  // No note: only the description.
  if (spec.note === undefined) {
    return [description];
  }
  return [description, element("p", { className: "permission__note", text: spec.note })];
}

/** Feedback line hidden until it has something to say. */
function hiddenFeedbackArea(): HTMLParagraphElement {
  const feedback = feedbackArea();
  feedback.hidden = true;
  return feedback;
}

/** Adds "Autoriser" and "Ouvrir les réglages" to each row. */
function bindRowActions(rows: PermissionRow[], refresh: () => void): void {
  for (const row of rows) {
    row.actions.append(createRequestPermissionButton(row, refresh), createOpenSettingsButton(row));
  }
}

/** Shows the system prompt, explains the outcome under the row, then re-checks the status. */
function createRequestPermissionButton(row: PermissionRow, refresh: () => void): HTMLButtonElement {
  const requestButton = button("Autoriser", () => {
    void runWhileBusy(requestButton, "Demande…", () => settlePermissionRequest(row.spec.request))
      .then((outcome) => showRowFeedback(row, describePermissionRequestOutcome(row.spec.kind, outcome)))
      .finally(refresh);
  });
  return requestButton;
}

/** Opens the matching System Settings pane; on failure, tells the user where to go by hand. */
function createOpenSettingsButton(row: PermissionRow): HTMLButtonElement {
  return button(
    "Ouvrir les réglages",
    () =>
      void openPrivacySettings(row.spec.kind).catch((error: unknown) =>
        showRowFeedback(row, describeOpenSettingsFailure(row.spec.kind, describeInvokeError(error))),
      ),
    "secondary",
  );
}

/** Writes a message under one row. */
function showRowFeedback(row: PermissionRow, message: PermissionFeedback): void {
  showFeedback(row.feedback, message.text, message.tone);
}

/** Fetches the status and, if still the latest check, updates badges, "Continuer" and feedback. */
async function refreshPermissionStatus(
  elements: PermissionElements,
  requirements: PermissionRequirements,
  isLatest: () => boolean,
): Promise<void> {
  try {
    const status = await getPermissionStatus();
    // A newer check started meanwhile: let it win.
    if (isLatest()) {
      applyPermissionStatus(elements, requirements, status);
    }
  } catch (error) {
    // Keep the last known badges; only report the failure.
    if (isLatest()) {
      showFeedback(elements.feedback, describeInvokeError(error), "error");
    }
  }
}

/** Updates every badge, the "Continuer" button and the summary from one status payload. */
function applyPermissionStatus(elements: PermissionElements, requirements: PermissionRequirements, status: PermissionStatus): void {
  elements.rows.forEach((row) => updateRowBadge(row, status));
  const missing = missingPermissions(status, requirements);
  elements.continueButton.disabled = !canContinuePermissionStep(status);
  showFeedback(elements.feedback, describeMissingPermissions(missing), missing.length === 0 ? "success" : "info");
}

/** Sets a row's badge text and tone from the latest status. */
function updateRowBadge(row: PermissionRow, status: PermissionStatus): void {
  const granted = row.spec.isGranted(status);
  row.badge.textContent = permissionStateLabel(granted);
  row.badge.dataset.granted = String(granted);
}
